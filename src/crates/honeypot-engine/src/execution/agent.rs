//! Agent sessions: the `agent` and `supervised` steps, sub-agents, and the quota
//! fallback.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use honeypot_config::resolve::{ResolvedAgent, ResolvedAgentStep, ResolvedSupervisedStep};
use honeypot_core::{ExecutionEvent, ExecutionStatus, PermissionDecision, StepId};
use honeypot_harness::{HarnessEvent, HarnessSession, SessionSpec};
use tokio::sync::watch;

use crate::artifacts::{HUMAN_FEEDBACK_MD, TASK_MD};
use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::scheduler::{AgentRequest, QuotaKey};
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{
    AgentId, AgentStatus, Role, SubAgentResult, ToolError, ToolRequest, engine_tool_name,
};

use super::ctx::{ExecutionCtx, Scope, SupervisorState};
use super::flow::{StepFail, StepOutcome, StepResult};
use super::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_ROLE, ENV_STEP};

/// One agent run: a session that plays one turn.
pub(crate) struct AgentRun {
    pub id: AgentId,
    pub slot: Arc<AgentSlot>,
    pub agent: ResolvedAgent,
    pub step: StepId,
    pub role: Role,
    pub workdir: PathBuf,
    pub prompt: String,
}

pub(crate) enum AgentOutcome {
    /// The turn completed; last complete message of the agent.
    Completed(Option<String>),
    Failed(String),
}

enum Attempt {
    Completed(Option<String>),
    Failed(String),
    Quota,
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::StepAgent => "step_agent",
        Role::Supervisor => "supervisor",
        Role::SubAgent => "sub_agent",
    }
}

fn effort_name(agent: &ResolvedAgent) -> Option<String> {
    agent
        .effort
        .and_then(|e| serde_json::to_value(e).ok())
        .and_then(|v| v.as_str().map(str::to_owned))
}

/// Runs the agent until its turn completes or fails. On an exhausted quota, the
/// fallback agent takes over (from the step checkpoint `restore`, if any); with
/// no fallback, the execution pauses until the quota comes back.
pub(crate) async fn run_with_fallback(
    ctx: &Arc<ExecutionCtx>,
    run: &mut AgentRun,
    restore: Option<&StepId>,
) -> Result<AgentOutcome, EngineError> {
    loop {
        match attempt(ctx, run).await? {
            Attempt::Completed(message) => return Ok(AgentOutcome::Completed(message)),
            Attempt::Failed(reason) => return Ok(AgentOutcome::Failed(reason)),
            Attempt::Quota => {}
        }
        let kind = run.agent.harness;
        ctx.services.quota.pause(kind);
        match run.agent.fallback.as_deref().cloned() {
            Some(fallback) => {
                // Same harness: keep scheduling it (the fallback may use another model).
                if fallback.harness != kind {
                    ctx.services.scheduler.pause_quota(QuotaKey::harness(kind));
                }
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore(step)?;
                }
                ctx.set_step(
                    &run.step,
                    honeypot_core::StepState::Running,
                    Some(format!(
                        "quota exhausted on {kind}: fallback to agent {}",
                        fallback.name
                    )),
                )?;
                ctx.with_agent(&run.id, |e| e.info.name = fallback.name.clone());
                run.agent = fallback;
            }
            None => {
                ctx.services.scheduler.pause_quota(QuotaKey::harness(kind));
                ctx.set_status(
                    ExecutionStatus::PausedQuota,
                    Some(format!("quota exhausted on {kind}")),
                )?;
                ctx.services.quota.wait_restored(kind).await;
                ctx.set_status(ExecutionStatus::Running, None)?;
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore(step)?;
                }
            }
        }
    }
}

async fn attempt(ctx: &Arc<ExecutionCtx>, run: &AgentRun) -> Result<Attempt, EngineError> {
    let kind = run.agent.harness;
    let Some(harness) = ctx.services.harnesses.get(kind) else {
        return Ok(Attempt::Failed(format!("no harness registered for {kind}")));
    };
    let bridged = ctx.services.harnesses.bridges_tools(kind);
    ctx.set_agent_status(&run.id, AgentStatus::Queued);
    let request = AgentRequest::new(ctx.project.clone(), QuotaKey::harness(kind))
        .with_execution(ctx.id.clone())
        .with_task(ctx.task.id.clone())
        .with_step(run.step.clone());
    let permit = ctx.services.scheduler.acquire(request).await;
    run.slot.set(permit).await;
    ctx.set_agent_status(&run.id, AgentStatus::Running);

    let env = BTreeMap::from([
        (ENV_EXECUTION.to_owned(), ctx.id.to_string()),
        (ENV_AGENT_ID.to_owned(), run.id.to_string()),
        (ENV_AGENT.to_owned(), run.agent.name.clone()),
        (ENV_STEP.to_owned(), run.step.to_string()),
        (ENV_ROLE.to_owned(), role_name(run.role).to_owned()),
    ]);
    let additional_dirs = ctx
        .workspace
        .repos()
        .iter()
        .map(|r| r.workdir.clone())
        .filter(|d| *d != run.workdir)
        .collect();
    let spec = SessionSpec {
        workdir: run.workdir.clone(),
        additional_dirs,
        model: run.agent.model.clone(),
        effort: effort_name(&run.agent),
        system_prompt: run.agent.instructions.clone(),
        mcp_config: None,
        resume: None,
        env,
    };
    let result = match harness.start(spec).await {
        Ok(mut session) => {
            let result = play_turn(ctx, run, session.as_mut(), bridged).await;
            if let Err(e) = session.stop().await {
                tracing::debug!(agent = %run.id, error = %e, "stopping the session");
            }
            result
        }
        Err(e) => Ok(Attempt::Failed(format!("cannot start the session: {e}"))),
    };
    run.slot.release().await;
    result
}

async fn play_turn(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    session: &mut dyn HarnessSession,
    bridged: bool,
) -> Result<Attempt, EngineError> {
    if let Err(e) = session.send(run.prompt.clone()).await {
        return Ok(Attempt::Failed(format!("cannot send the prompt: {e}")));
    }
    let agent = run.id.to_string();
    let mut last_message = None;
    loop {
        let Some(event) = session.next_event().await else {
            return Ok(Attempt::Failed(
                "the session ended before completing its turn".to_owned(),
            ));
        };
        match event {
            HarnessEvent::SessionStarted { .. } | HarnessEvent::ToolResult { .. } => {}
            HarnessEvent::MessageDelta { text } => ctx.emit(EngineEvent::Delta {
                execution: ctx.id.clone(),
                step: run.step.clone(),
                agent: agent.clone(),
                text,
            }),
            HarnessEvent::Message { text } => {
                ctx.append(ExecutionEvent::AgentMessage {
                    step: run.step.clone(),
                    agent: agent.clone(),
                    text: text.clone(),
                })?;
                last_message = Some(text);
            }
            HarnessEvent::ToolCall { name, input, .. } => {
                ctx.append(ExecutionEvent::ToolCall {
                    step: run.step.clone(),
                    agent: agent.clone(),
                    tool: name.clone(),
                    input: input.clone(),
                })?;
                if bridged && engine_tool_name(&name).is_some() {
                    let outcome = match ToolRequest::from_call(&name, input) {
                        Ok(request) => crate::tools::dispatch(ctx, &run.id, request).await,
                        Err(e) => Err(e),
                    };
                    if let Err(e) = outcome {
                        log_tool_error(run, &name, &e);
                    }
                }
            }
            HarnessEvent::PermissionRequested {
                request_id,
                tool,
                input,
            } => {
                let decision = ctx
                    .ask_permission(&run.step, &agent, &tool, input, Some(&run.slot))
                    .await?;
                let decision = match decision {
                    PermissionDecision::AllowOnce | PermissionDecision::AllowAlways => {
                        honeypot_harness::PermissionDecision::Allow
                    }
                    PermissionDecision::Deny => honeypot_harness::PermissionDecision::Deny,
                };
                if let Err(e) = session.answer_permission(&request_id, decision).await {
                    return Ok(Attempt::Failed(format!(
                        "cannot answer the permission: {e}"
                    )));
                }
            }
            HarnessEvent::TurnCompleted { .. } => return Ok(Attempt::Completed(last_message)),
            HarnessEvent::QuotaExhausted { .. } => return Ok(Attempt::Quota),
            HarnessEvent::Error { message } => return Ok(Attempt::Failed(message)),
            HarnessEvent::Exited { code } => {
                return Ok(Attempt::Failed(format!(
                    "the harness exited during the turn (code {code:?})"
                )));
            }
        }
    }
}

fn log_tool_error(run: &AgentRun, tool: &str, error: &ToolError) {
    tracing::warn!(agent = %run.id, tool, error = %error, "tool call failed");
}

/// The prompt of an agent: the task, its inputs and the outputs it must write.
fn build_prompt(
    ctx: &ExecutionCtx,
    scope: &Scope,
    inputs: &[String],
    outputs: &[String],
    extra: Option<&str>,
) -> String {
    let task = &ctx.task;
    let mut out = format!("# Task: {}\n\n", task.title);
    if !task.description.trim().is_empty() {
        out.push_str(task.description.trim_end());
        out.push_str("\n\n");
    }
    if !task.success_criteria.is_empty() {
        out.push_str("## Success criteria\n\n");
        for c in &task.success_criteria {
            out.push_str(&format!("- {c}\n"));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Task statement: {}\n\n",
        scope.artifacts.path(TASK_MD).display()
    ));
    if !inputs.is_empty() {
        out.push_str("## Inputs\n\n");
        for name in inputs {
            if scope.artifacts.exists(name) {
                out.push_str(&format!(
                    "- {name}: {}\n",
                    scope.artifacts.path(name).display()
                ));
            } else {
                out.push_str(&format!("- {name}: (not available)\n"));
            }
        }
        out.push('\n');
    }
    if inputs.iter().any(|i| i == HUMAN_FEEDBACK_MD) && scope.artifacts.exists(HUMAN_FEEDBACK_MD) {
        out.push_str(
            "A human reviewed the previous attempt: address the feedback in human_feedback.md.\n\n",
        );
    }
    if !outputs.is_empty() {
        out.push_str(
            "## Outputs\n\nWrite each of these artifacts with the `write_artifact` tool:\n\n",
        );
        for name in outputs {
            out.push_str(&format!("- {name}\n"));
        }
        out.push('\n');
    }
    if let Some(extra) = extra {
        out.push_str(extra.trim_end());
        out.push('\n');
    }
    out
}

fn missing_outputs(scope: &Scope, outputs: &[String]) -> Vec<String> {
    outputs
        .iter()
        .filter(|o| !scope.artifacts.exists(o))
        .cloned()
        .collect()
}

fn workdir_of(ctx: &ExecutionCtx, id: &AgentId) -> Result<PathBuf, EngineError> {
    ctx.with_agent(id, |e| e.workdir.clone())
        .ok_or_else(|| EngineError::Invalid(format!("agent {id} is not registered")))
}

// ---------------------------------------------------------------------------
// agent step
// ---------------------------------------------------------------------------

pub(crate) async fn agent_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedAgentStep,
    id: &StepId,
) -> StepResult {
    let mut inputs: Vec<String> = step.input.iter().map(str::to_owned).collect();
    if ctx.take_feedback_target(id)
        && scope.artifacts.exists(HUMAN_FEEDBACK_MD)
        && !inputs.iter().any(|i| i == HUMAN_FEEDBACK_MD)
    {
        inputs.push(HUMAN_FEEDBACK_MD.to_owned());
    }
    let outputs: Vec<String> = step.output.iter().map(str::to_owned).collect();
    ctx.materialize(scope, inputs.iter().map(String::as_str))?;
    let prompt = build_prompt(ctx, scope, &inputs, &outputs, None);
    let (agent_id, slot) = ctx.register_agent(
        &step.agent.name,
        id,
        Role::StepAgent,
        scope,
        step.workdir.clone(),
        None,
        None,
    )?;
    let mut run = AgentRun {
        workdir: workdir_of(ctx, &agent_id)?,
        id: agent_id.clone(),
        slot,
        agent: step.agent.clone(),
        step: id.clone(),
        role: Role::StepAgent,
        prompt,
    };
    let outcome = run_with_fallback(ctx, &mut run, Some(id)).await;
    ctx.release_all_claims(&agent_id);
    let result = match outcome? {
        AgentOutcome::Completed(_) => {
            let missing = missing_outputs(scope, &outputs);
            if missing.is_empty() {
                Ok(StepOutcome::Done)
            } else {
                Err(StepFail::Failed(format!(
                    "agent {} did not write: {}",
                    run.agent.name,
                    missing.join(", ")
                )))
            }
        }
        AgentOutcome::Failed(reason) => Err(StepFail::Failed(reason)),
    };
    let status = if result.is_ok() {
        AgentStatus::Succeeded
    } else {
        AgentStatus::Failed
    };
    ctx.set_agent_status(&agent_id, status);
    result
}

// ---------------------------------------------------------------------------
// supervised step
// ---------------------------------------------------------------------------

fn supervisor_instructions(step: &ResolvedSupervisedStep) -> String {
    let mut out = String::from(
        "## Supervision\n\nYou coordinate sub-agents. Start them with `spawn_agent`, wait for \
         them with `wait_agent`, then call `complete_step` once their work is done \
         (it is refused while a sub-agent runs).\n\nAllowed agents:\n\n",
    );
    for agent in &step.allowed_agents {
        out.push_str(&format!("- {}\n", agent.name));
    }
    if let Some(max) = step.max_agents {
        out.push_str(&format!("\nAt most {max} sub-agent(s) at a time.\n"));
    }
    out
}

pub(crate) async fn supervised_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedSupervisedStep,
    id: &StepId,
) -> StepResult {
    let inputs: Vec<String> = step.input.iter().map(str::to_owned).collect();
    let outputs: Vec<String> = step.output.iter().map(str::to_owned).collect();
    ctx.materialize(scope, inputs.iter().map(String::as_str))?;
    let prompt = build_prompt(
        ctx,
        scope,
        &inputs,
        &outputs,
        Some(&supervisor_instructions(step)),
    );
    let supervisor = Arc::new(SupervisorState {
        step: id.clone(),
        allowed: step.allowed_agents.clone(),
        max_agents: step.max_agents,
        scope: scope.clone(),
        children: Default::default(),
        handles: Default::default(),
        completed: AtomicBool::new(false),
    });
    let (agent_id, slot) = ctx.register_agent(
        &step.supervisor.name,
        id,
        Role::Supervisor,
        scope,
        None,
        None,
        Some(Arc::clone(&supervisor)),
    )?;
    let mut run = AgentRun {
        workdir: workdir_of(ctx, &agent_id)?,
        id: agent_id.clone(),
        slot,
        agent: step.supervisor.clone(),
        step: id.clone(),
        role: Role::Supervisor,
        prompt,
    };
    let outcome = run_with_fallback(ctx, &mut run, Some(id)).await;
    // Sub-agents still running when the supervisor stops are stopped too.
    let leftovers = supervisor.running_children();
    supervisor.abort_children();
    for child in &leftovers {
        if let Some(slot) = ctx.with_agent(child, |e| Arc::clone(&e.slot)) {
            slot.release().await;
        }
        ctx.set_agent_status(child, AgentStatus::Failed);
        ctx.release_all_claims(child);
    }
    ctx.release_all_claims(&agent_id);
    let result = match outcome? {
        AgentOutcome::Completed(_) if !supervisor.completed.load(Ordering::SeqCst) => {
            Err(StepFail::Failed(format!(
                "supervisor {} ended without calling complete_step",
                run.agent.name
            )))
        }
        AgentOutcome::Completed(_) => {
            let missing = missing_outputs(scope, &outputs);
            if missing.is_empty() {
                Ok(StepOutcome::Done)
            } else {
                Err(StepFail::Failed(format!(
                    "supervised step did not produce: {}",
                    missing.join(", ")
                )))
            }
        }
        AgentOutcome::Failed(reason) => Err(StepFail::Failed(reason)),
    };
    let status = if result.is_ok() {
        AgentStatus::Succeeded
    } else {
        AgentStatus::Failed
    };
    ctx.set_agent_status(&agent_id, status);
    result
}

/// `spawn_agent`: starts a sub-agent of `supervisor` on its own task.
pub(crate) fn spawn_sub_agent(
    ctx: &Arc<ExecutionCtx>,
    parent: &AgentId,
    supervisor: &Arc<SupervisorState>,
    name: &str,
    prompt: &str,
    repo: Option<String>,
) -> Result<AgentId, ToolError> {
    if supervisor.completed.load(Ordering::SeqCst) {
        return Err(ToolError::refused("the step is already completed"));
    }
    let agent = supervisor
        .allowed
        .iter()
        .find(|a| a.name == name)
        .cloned()
        .ok_or_else(|| {
            ToolError::forbidden(format!("agent {name:?} is not allowed in this step"))
        })?;
    if let Some(max) = supervisor.max_agents
        && supervisor.running_children().len() >= max as usize
    {
        return Err(ToolError::refused(format!(
            "{max} sub-agent(s) already running: wait for one first"
        )));
    }
    let (id, slot) = ctx.register_agent(
        name,
        &supervisor.step,
        Role::SubAgent,
        &supervisor.scope,
        repo,
        Some(parent.clone()),
        None,
    )?;
    let full_prompt = build_prompt(ctx, &supervisor.scope, &[], &[], Some(prompt));
    let mut run = AgentRun {
        workdir: workdir_of(ctx, &id)?,
        id: id.clone(),
        slot,
        agent,
        step: supervisor.step.clone(),
        role: Role::SubAgent,
        prompt: full_prompt,
    };
    let (tx, rx) = watch::channel(None);
    lock(&supervisor.children).insert(id.clone(), rx);
    let task_ctx = Arc::clone(ctx);
    let handle = tokio::spawn(async move {
        let outcome = run_with_fallback(&task_ctx, &mut run, None).await;
        task_ctx.release_all_claims(&run.id);
        let result = match outcome {
            Ok(AgentOutcome::Completed(message)) => SubAgentResult {
                agent: run.id.clone(),
                name: run.agent.name.clone(),
                succeeded: true,
                message,
                error: None,
            },
            Ok(AgentOutcome::Failed(error)) => SubAgentResult {
                agent: run.id.clone(),
                name: run.agent.name.clone(),
                succeeded: false,
                message: None,
                error: Some(error),
            },
            Err(e) => SubAgentResult {
                agent: run.id.clone(),
                name: run.agent.name.clone(),
                succeeded: false,
                message: None,
                error: Some(e.to_string()),
            },
        };
        let status = if result.succeeded {
            AgentStatus::Succeeded
        } else {
            AgentStatus::Failed
        };
        task_ctx.set_agent_status(&run.id, status);
        let _ = tx.send(Some(result));
    });
    lock(&supervisor.handles).push(handle);
    Ok(id)
}
