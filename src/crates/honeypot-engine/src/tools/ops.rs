//! Execution of each tool against a live execution.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use honeypot_core::{ExecutionId, HumanRequestKind};

use crate::actions::run_locked_check;
use crate::artifacts::{ArtifactScope, VERDICT, is_reserved};
use crate::events::EngineEvent;
use crate::execution::ctx::{ExecutionCtx, Scope};
use crate::execution::team::{Crew, SpawnSpec, Team, spawn};
use crate::execution::worktrees::{self, Naming, NewWorktree};
use crate::runs::{self, RunSpec};
use crate::scheduler::WaitReason;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::workspace::Workspace;

use super::{
    AgentId, AgentInfo, AgentStatus, CheckResult, Role, ScratchpadScope, SubAgentResult,
    TaskProposal, ToolError, ToolErrorCode, ToolRequest, ToolResponse, VerdictRecord,
};

type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// What the engine knows about the caller.
struct CallerView {
    info: AgentInfo,
    slot: Arc<AgentSlot>,
    scope: Scope,
    workdir: PathBuf,
    workspace: Arc<Workspace>,
    team: Arc<Team>,
    crew: Arc<Crew>,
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
                workspace: Arc::clone(&e.place.workspace),
                team: Arc::clone(&e.team),
                crew: Arc::clone(&e.crew),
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
            let mut recipients = ctx.deliver(me, &to, &text);
            if recipients.is_empty()
                && let Some(run) = ctx.services.execution(&ExecutionId::from(to.as_str()))
                && run.task.id == ctx.task.id
            {
                recipients = run.deliver_from_run(&format!("{} of {}", me.id, ctx.id), &text);
            }
            if recipients.is_empty() {
                return Err(ToolError::not_found(format!(
                    "no live agent or run called {to:?}"
                )));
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
            available: caller.crew.allowed.iter().map(|a| a.name.clone()).collect(),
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
            key,
            label,
            worktree,
        } => {
            let spec = SpawnSpec {
                profile: agent,
                prompt,
                repo,
                key,
                label,
                worktree,
            };
            let spawned = spawn(ctx, &me.id, spec).await?;
            Ok(ToolResponse::Spawned {
                agent: spawned.agent,
                existing: spawned.existing,
                worktree: spawned.worktree,
                branch: spawned.branch,
            })
        }
        ToolRequest::CreateWorktree { name, repos, base } => {
            let new = NewWorktree {
                naming: Naming::Exact(name.trim().to_owned()),
                repos,
                base: base.filter(|b| !b.trim().is_empty()),
            };
            let (place, existing) = worktrees::create(ctx, &me.id, new).await?;
            Ok(ToolResponse::Worktree {
                name: place.worktree.clone().unwrap_or_default(),
                branch: place.branch().unwrap_or_default(),
                existing,
                repos: place
                    .workspace
                    .repos()
                    .iter()
                    .map(|r| (r.name.clone(), r.workdir.clone()))
                    .collect(),
            })
        }
        ToolRequest::WaitAgent { agents } => {
            let results = wait_agents(caller, agents).await?;
            Ok(ToolResponse::Waited { results })
        }
        ToolRequest::ReadResult { agent } => {
            let result = team_of(ctx, me, &agent)?.result(&agent).flatten();
            let status = ctx
                .with_agent(&agent, |e| e.info.status)
                .unwrap_or(match &result {
                    None => AgentStatus::Running,
                    Some(r) if r.succeeded => AgentStatus::Succeeded,
                    Some(_) => AgentStatus::Failed,
                });
            if result.is_some() {
                caller.team.mark_told([agent]);
            }
            Ok(ToolResponse::AgentResult { status, result })
        }
        ToolRequest::StopAgent { agent } => {
            let team = team_of(ctx, me, &agent)?;
            let reason = format!("stopped by {}", me.id);
            if ctx.with_agent(&agent, |_| ()).is_none() {
                let stopped = team.stop_run(&agent, &reason);
                caller.team.mark_told([agent.clone()]);
                return Ok(ToolResponse::Stopped {
                    agents: stopped.then_some(agent).into_iter().collect(),
                });
            }
            // On its own task: a caller that hangs up does not leave the branch half stopped.
            let (stopper, top) = (Arc::clone(ctx), agent.clone());
            let agents = tokio::spawn(async move { stopper.stop_branch(&top, &reason).await })
                .await
                .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))?;
            caller.team.mark_told([agent]);
            Ok(ToolResponse::Stopped { agents })
        }
        ToolRequest::CompleteStep { summary: _ } => {
            supervisor_only(caller)?;
            let running = caller.team.running();
            if !running.is_empty() {
                let names: Vec<String> = running.iter().map(ToString::to_string).collect();
                return Err(ToolError::refused(format!(
                    "sub-agents still running: {}",
                    names.join(", ")
                )));
            }
            caller.team.complete();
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
        ToolRequest::StartRun {
            key,
            prompt,
            title,
            orchestration,
            project,
            repos,
            inputs,
        } => {
            supervisor_only(caller)?;
            let spec = RunSpec {
                key,
                prompt,
                title,
                orchestration,
                project,
                repos,
                inputs,
            };
            // On its own task: a caller that hangs up leaves no run that nobody follows.
            let (starter, agent) = (Arc::clone(ctx), me.id.clone());
            let (started, branch) =
                tokio::spawn(async move { runs::start(&starter, &agent, spec).await })
                    .await
                    .map_err(internal)??;
            Ok(ToolResponse::RunStarted {
                run: AgentId::from(started.execution.as_str()),
                orchestration: started.orchestration,
                branch,
                existing: started.existing,
            })
        }
    }
}

fn supervisor_only(caller: &CallerView) -> Result<(), ToolError> {
    if caller.info.role == Role::Supervisor {
        Ok(())
    } else {
        Err(ToolError::forbidden(
            "only the supervisor of a supervised step can use this tool",
        ))
    }
}

/// The team `id` (an agent or a run) belongs to. An agent only reads and stops what is in
/// its own branch.
fn team_of(ctx: &ExecutionCtx, me: &AgentInfo, id: &AgentId) -> Result<Arc<Team>, ToolError> {
    std::iter::once(me.id.clone())
        .chain(ctx.descendants(&me.id))
        .filter_map(|above| ctx.with_agent(&above, |e| Arc::clone(&e.team)))
        .find(|team| team.result(id).is_some())
        .ok_or_else(|| ToolError::invalid(format!("{id} is not one of your agents")))
}

async fn wait_agents(
    caller: &CallerView,
    agents: Vec<AgentId>,
) -> Result<Vec<SubAgentResult>, ToolError> {
    let receivers = caller.team.follow(agents)?;
    let wait = async move {
        let mut results = Vec::with_capacity(receivers.len());
        for mut rx in receivers {
            if let Ok(result) = rx.wait_for(Option::is_some).await {
                results.extend(result.clone());
            }
        }
        results
    };
    let results = caller.slot.wait(WaitReason::SubAgents, wait).await;
    caller
        .team
        .mark_told(results.iter().map(|r| r.agent.clone()));
    Ok(results)
}

async fn run_check(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    repo: Option<String>,
    check: &str,
) -> Result<ToolResponse, ToolError> {
    let repo_name = repo
        .or_else(|| caller.info.repo.clone())
        .or_else(|| caller.workspace.repos().first().map(|r| r.name.clone()))
        .ok_or_else(|| ToolError::invalid("no repository is selected"))?;
    let ws = caller.workspace.repo(&repo_name)?;
    let command = ws.checks.get(check).cloned().ok_or_else(|| {
        ToolError::invalid(format!(
            "repository {repo_name:?} declares no check {check:?}"
        ))
    })?;
    // One build/test at a time per repository (shared target folder).
    let out = run_locked_check(&ctx.services.check_locks, &ws.workdir, &command).await?;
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
