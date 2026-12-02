//! Execution of each tool against a live execution.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use honeypot_core::HumanRequestKind;

use crate::actions::run_shell;
use crate::artifacts::{ArtifactScope, VERDICT, is_reserved};
use crate::events::EngineEvent;
use crate::execution::ctx::{ExecutionCtx, Scope, SupervisorState};
use crate::execution::spawn_sub_agent;
use crate::scheduler::WaitReason;
use crate::slot::AgentSlot;
use crate::sync::lock;

use super::{
    AgentId, AgentInfo, CheckResult, Role, ScratchpadScope, SubAgentResult, TaskProposal,
    ToolError, ToolErrorCode, ToolRequest, ToolResponse, VerdictRecord,
};

type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// What the engine knows about the caller.
pub(super) struct CallerView {
    pub info: AgentInfo,
    pub slot: Arc<AgentSlot>,
    scope: Scope,
    workdir: PathBuf,
    supervisor: Option<Arc<SupervisorState>>,
}

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

/// Executes `request` for agent `agent` of `ctx`.
pub(crate) fn dispatch<'a>(
    ctx: &'a Arc<ExecutionCtx>,
    agent: &'a AgentId,
    request: ToolRequest,
) -> BoxFut<'a, Result<ToolResponse, ToolError>> {
    Box::pin(async move {
        let caller = ctx
            .with_agent(agent, |e| CallerView {
                info: e.info.clone(),
                slot: Arc::clone(&e.slot),
                scope: e.scope.clone(),
                workdir: e.workdir.clone(),
                supervisor: e.supervisor.clone(),
            })
            .ok_or_else(|| ToolError::not_found(format!("agent {agent}")))?;
        run(ctx, &caller, request).await
    })
}

async fn run(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    request: ToolRequest,
) -> Result<ToolResponse, ToolError> {
    let me = &caller.info;
    match request {
        ToolRequest::AskHuman { question } => {
            let answer = ctx
                .ask_human_as(
                    &me.step,
                    Some(&me.id),
                    HumanRequestKind::AskHuman,
                    question,
                    Some(&caller.slot),
                )
                .await?;
            Ok(ToolResponse::HumanAnswer { answer })
        }
        ToolRequest::RequestPermission { tool, input } => {
            let decision = ctx
                .ask_permission(&me.step, me.id.as_str(), &tool, input, Some(&caller.slot))
                .await?;
            Ok(ToolResponse::Permission { decision })
        }
        ToolRequest::RunCheck { repo, check } => run_check(ctx, caller, repo, &check).await,
        ToolRequest::ScratchpadRead { scope } => {
            let path = ctx.scratchpad_path(scope == ScratchpadScope::Project);
            let content = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(internal(e)),
            };
            Ok(ToolResponse::Scratchpad { content })
        }
        ToolRequest::ScratchpadWrite {
            scope,
            content,
            append,
        } => {
            let path = ctx.scratchpad_path(scope == ScratchpadScope::Project);
            let _guard = lock(&ctx.scratchpad_lock);
            write_scratchpad(&path, &content, append).map_err(internal)?;
            Ok(ToolResponse::Ok)
        }
        ToolRequest::SendMessage { to, text } => {
            let recipients = ctx.deliver(me, &to, &text);
            if recipients.is_empty() {
                return Err(ToolError::not_found(format!("no live agent called {to:?}")));
            }
            Ok(ToolResponse::MessageSent { recipients })
        }
        ToolRequest::ReadMessages => {
            let messages = ctx
                .with_agent(&me.id, |e| std::mem::take(&mut e.mailbox))
                .unwrap_or_default();
            Ok(ToolResponse::Messages { messages })
        }
        ToolRequest::ListAgents => Ok(ToolResponse::Agents {
            agents: ctx.agents(),
        }),
        ToolRequest::ClaimFile { path } => Ok(ToolResponse::Claimed {
            also_claimed_by: ctx.claim(&path, &me.id),
        }),
        ToolRequest::ReleaseFile { path } => {
            ctx.release_claim(&path, &me.id);
            Ok(ToolResponse::Ok)
        }
        ToolRequest::SpawnAgent {
            agent,
            prompt,
            repo,
        } => {
            let supervisor = supervisor_of(caller)?;
            let id = spawn_sub_agent(ctx, &me.id, supervisor, &agent, &prompt, repo)?;
            Ok(ToolResponse::Spawned { agent: id })
        }
        ToolRequest::WaitAgent { agents } => {
            let supervisor = supervisor_of(caller)?;
            let results = wait_agents(caller, supervisor, agents).await?;
            Ok(ToolResponse::Waited { results })
        }
        ToolRequest::CompleteStep { summary: _ } => {
            let supervisor = supervisor_of(caller)?;
            let running = supervisor.running_children();
            if !running.is_empty() {
                let names: Vec<String> = running.iter().map(ToString::to_string).collect();
                return Err(ToolError::refused(format!(
                    "sub-agents still running: {}",
                    names.join(", ")
                )));
            }
            supervisor.completed.store(true, Ordering::SeqCst);
            Ok(ToolResponse::Ok)
        }
        ToolRequest::WriteArtifact {
            name,
            content,
            path,
        } => write_artifact(ctx, caller, &name, content, path),
        ToolRequest::SubmitVerdict {
            verdict,
            points,
            criteria,
        } => {
            let step_local = me
                .step
                .as_str()
                .strip_prefix(caller.scope.prefix.as_str())
                .unwrap_or(me.step.as_str())
                .to_owned();
            let record = VerdictRecord {
                verdict,
                points,
                criteria,
                agent: me.name.clone(),
                step: me.step.clone(),
                step_local,
            };
            let json = serde_json::to_vec_pretty(&record).map_err(internal)?;
            ctx.put_artifact(&caller.scope, &me.step, VERDICT, &json)?;
            ctx.record_verdict(record);
            Ok(ToolResponse::Ok)
        }
        ToolRequest::ProposeTask {
            title,
            description,
            success_criteria,
        } => {
            ctx.emit(EngineEvent::TaskProposed {
                execution: ctx.id.clone(),
                proposal: TaskProposal {
                    title,
                    description,
                    success_criteria,
                    proposed_by: me.name.clone(),
                    step: me.step.clone(),
                },
            });
            Ok(ToolResponse::Ok)
        }
        request @ (ToolRequest::DelegateTask { .. }
        | ToolRequest::WaitTask { .. }
        | ToolRequest::TaskStatus { .. }
        | ToolRequest::MessageTask { .. }
        | ToolRequest::ReportProgress { .. }
        | ToolRequest::AskParent { .. }
        | ToolRequest::AnswerQuestion { .. }
        | ToolRequest::EscalateQuestion { .. }) => {
            super::workstream_ops::run(ctx, caller, request).await
        }
    }
}

pub(super) fn supervisor_of(caller: &CallerView) -> Result<&Arc<SupervisorState>, ToolError> {
    match (&caller.supervisor, caller.info.role) {
        (Some(supervisor), Role::Supervisor) => Ok(supervisor),
        _ => Err(ToolError::forbidden(
            "only the supervisor of a supervised step can use this tool",
        )),
    }
}

async fn wait_agents(
    caller: &CallerView,
    supervisor: &SupervisorState,
    agents: Vec<AgentId>,
) -> Result<Vec<SubAgentResult>, ToolError> {
    let receivers = {
        let children = lock(&supervisor.children);
        if agents.is_empty() {
            children
                .iter()
                .map(|(id, rx)| (id.clone(), rx.clone()))
                .collect::<Vec<_>>()
        } else {
            let mut out = Vec::new();
            for id in agents {
                let rx = children.get(&id).ok_or_else(|| {
                    ToolError::invalid(format!("{id} is not a sub-agent of this step"))
                })?;
                out.push((id, rx.clone()));
            }
            out
        }
    };
    let wait = async move {
        let mut results = Vec::with_capacity(receivers.len());
        for (id, mut rx) in receivers {
            let result = rx
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|r| r.clone());
            results.push(result.unwrap_or_else(|| SubAgentResult {
                agent: id.clone(),
                name: id.to_string(),
                succeeded: false,
                message: None,
                error: Some("the sub-agent was stopped".to_owned()),
            }));
        }
        results
    };
    Ok(caller.slot.wait(WaitReason::SubAgents, wait).await)
}

async fn run_check(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    repo: Option<String>,
    check: &str,
) -> Result<ToolResponse, ToolError> {
    let repo_name = repo
        .or_else(|| caller.info.repo.clone())
        .or_else(|| ctx.workspace.repos().first().map(|r| r.name.clone()))
        .ok_or_else(|| ToolError::invalid("no repository is selected"))?;
    let ws = ctx.workspace.repo(&repo_name)?;
    let command = ws.checks.get(check).cloned().ok_or_else(|| {
        ToolError::invalid(format!(
            "repository {repo_name:?} declares no check {check:?}"
        ))
    })?;
    // One build/test at a time per repository (shared target folder).
    let _guard = ctx.services.check_locks.lock(ws.workdir.clone()).await;
    let out = run_shell(&command, &ws.workdir).await?;
    Ok(ToolResponse::Check(CheckResult {
        repo: repo_name,
        check: check.to_owned(),
        command,
        exit_code: out.exit_code,
        success: out.success(),
        output: out.tail(),
    }))
}

fn write_scratchpad(path: &Path, content: &str, append: bool) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if append {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        file.write_all(content.as_bytes())
    } else {
        std::fs::write(path, content)
    }
}

fn write_artifact(
    ctx: &ExecutionCtx,
    caller: &CallerView,
    name: &str,
    content: Option<String>,
    path: Option<String>,
) -> Result<ToolResponse, ToolError> {
    ArtifactScope::validate_name(name)?;
    if is_reserved(name) {
        return Err(ToolError::invalid(format!(
            "{name} is provided by the engine and cannot be written"
        )));
    }
    let bytes = match (content, path) {
        (Some(content), None) => content.into_bytes(),
        (None, Some(path)) => {
            let path = caller.workdir.join(path);
            std::fs::read(&path)
                .map_err(|e| ToolError::invalid(format!("cannot read {}: {e}", path.display())))?
        }
        _ => {
            return Err(ToolError::invalid(
                "give exactly one of `content` and `path`",
            ));
        }
    };
    if name.ends_with(".json") && serde_json::from_slice::<serde_json::Value>(&bytes).is_err() {
        return Err(ToolError::invalid(format!("{name} is not valid JSON")));
    }
    let written = ctx.put_artifact(&caller.scope, &caller.info.step, name, &bytes)?;
    Ok(ToolResponse::ArtifactWritten {
        name: caller.scope.artifacts.journal_name(name),
        path: written.display().to_string(),
    })
}
