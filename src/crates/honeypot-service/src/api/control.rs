//! Human control of a running execution (spec §8): pause / resume, cancel the current
//! step, go back before a step. Also what the cockpit shows next to it: the agents
//! (lanes), the use of each harness.

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::projection::{
    AccountsInUse, AgentPulse, AgentWait, ExecutionState, RequestCount, SharedFile, TaskRecord,
};
use honeypot_core::{ExecutionId, StepId};
use honeypot_engine::tools::{AgentInfo, AgentStatus, Role};
use honeypot_engine::{Engine, EngineError};
use serde::{Deserialize, Serialize};

use std::sync::Arc;

use honeypot_core::{ExecutionStatus, HarnessKind};

use honeypot_engine::scheduler::QuotaKey;

use super::executions::{ExecutionView, checked_ref, lookup, view};
use super::runs::{started_runs, task_spec};
use super::{ApiJson, ApiQuery, execution_id};
use crate::AppState;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// Engine errors of a control action on an execution that exists.
fn control_error(id: &ExecutionId, e: EngineError) -> ApiError {
    match e {
        EngineError::UnknownExecution(_) => {
            ApiError::conflict("not_running", format!("execution {id} is not running"))
        }
        other => other.into(),
    }
}

fn current(core: &Core, id: &ExecutionId) -> ApiResult<Json<ExecutionView>> {
    let (exec, st) = lookup(core, id)?;
    Ok(Json(view(core, id, &exec, st)))
}

/// Pause: the agent turns already running finish, nothing new starts (no step, no
/// agent, no retry) until `resume`. Idempotent.
pub async fn pause(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<ExecutionView>> {
    let core = &state.core;
    let id = execution_id(execution);
    checked_ref(core, &id)?;
    core.engine.pause(&id).map_err(|e| control_error(&id, e))?;
    current(core, &id)
}

/// Resume: a paused execution goes on; an `Interrupted` one (the service stopped while
/// it ran) starts again from its first step that did not succeed (§8).
pub async fn resume(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<ExecutionView>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, st) = lookup(core, &id)?;
    let live = core.engine.live_executions().contains(&id);
    if !live && st.lifecycle == ExecutionStatus::Interrupted {
        resume_interrupted(core, &id, &exec).await?;
    } else {
        core.engine.resume(&id).map_err(|e| control_error(&id, e))?;
    }
    core.wake_task_of(&id);
    current(core, &id)
}

/// Runs an interrupted execution again, with the task as the project knows it now.
async fn resume_interrupted(core: &Arc<Core>, id: &ExecutionId, exec: &ExecRef) -> ApiResult<()> {
    let runtime = core.task(&exec.task)?;
    let _gate = runtime.gate.lock().await;
    // The project it was started with may be unlinked since.
    let board = core.board();
    let record = board
        .tasks
        .get(&exec.task)
        .ok_or_else(|| super::tasks::unknown_task(&exec.task))?;
    resume_locked(core, id, exec, record).await
}

/// At service start: the runs that were only waiting for the human at a gate ask again
/// (§14). No agent starts. A run an agent started comes back with that agent.
pub(crate) async fn reopen_gates(core: &Arc<Core>) {
    let deleting = core.deleting_tasks();
    let board = core.board();
    for (task, record) in &board.tasks {
        if record.is_closed() || deleting.contains(task) {
            continue;
        }
        for id in record.human_executions() {
            let Some(exec) = core.exec_ref(id) else {
                continue;
            };
            if !core
                .exec_state(id)
                .is_some_and(|st| Engine::stopped_at_gate(&st))
            {
                continue;
            }
            // It stays interrupted, with its Resume button, when it cannot go on.
            if let Err(e) = resume_interrupted(core, id, &exec).await {
                tracing::warn!(execution = %id, error = %e.message, "cannot ask the user again after the restart");
            }
        }
    }
}

/// Nobody goes on with a review that a stop of the service cut (§8): the task says that it failed,
/// and the human asks for another one.
pub(super) fn check_not_review(exec: &ExecRef) -> ApiResult<()> {
    if exec.reviews {
        return Err(ApiError::conflict(
            "review_over",
            "a review that was cut is not resumed: ask for another one",
        ));
    }
    Ok(())
}

/// [`resume_interrupted`], for a caller that holds the gate of the task.
pub(crate) async fn resume_locked(
    core: &Core,
    id: &ExecutionId,
    exec: &ExecRef,
    record: &TaskRecord,
) -> ApiResult<()> {
    check_not_review(exec)?;
    let origin = record.execution(id).and_then(|e| e.origin.as_ref());
    let mut task = task_spec(&exec.task, record, origin);
    super::points::restore(record, id, &mut task.description);
    task.started_runs = started_runs(core, record, id);
    let engine = core.engine.clone();
    let (project, folder, execution) = (exec.project.clone(), exec.folder.clone(), id.clone());
    // Restoring a checkpoint runs git: off the async threads.
    let handle = tokio::task::spawn_blocking(move || {
        engine.resume_interrupted(&project, &execution, &folder, task)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(|e| match e {
        EngineError::NotInterrupted(_)
        | EngineError::UnknownRepo(_)
        | EngineError::Talking(_)
        | EngineError::WorkspaceGone => ApiError::from(e),
        other => ApiError::invalid("resume_failed", other.to_string()),
    })?;
    core.forget_settled(id);
    let waiter = id.clone();
    tokio::spawn(async move {
        let outcome = handle.wait().await;
        tracing::info!(execution = %waiter, status = ?outcome.status, "resumed execution ended");
    });
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct CancelStepBody {
    /// Step to cancel; absent = the innermost running step.
    #[serde(default)]
    step: Option<StepId>,
}

#[derive(Serialize)]
pub struct CancelledStep {
    /// The step that was stopped. It fails and follows its `on_error`.
    step: StepId,
    execution: ExecutionView,
}

/// "Cancel this step": stops its agents, withdraws its pending requests; the step
/// fails ("cancelled by the human") and its `on_error` applies (§7).
pub async fn cancel_step(
    State(state): State<AppState>,
    Path(execution): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Json<CancelledStep>> {
    let core = &state.core;
    let id = execution_id(execution);
    checked_ref(core, &id)?;
    // The body is optional: no body = the innermost running step.
    let body: CancelStepBody = if body.iter().all(u8::is_ascii_whitespace) {
        CancelStepBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| {
            ApiError::new(
                axum::http::StatusCode::BAD_REQUEST,
                "bad_request",
                e.to_string(),
            )
        })?
    };
    let step = core
        .engine
        .cancel_step(&id, body.step.as_ref())
        .map_err(|e| control_error(&id, e))?;
    let Json(execution) = current(core, &id)?;
    Ok(Json(CancelledStep { step, execution }))
}

#[derive(Deserialize)]
pub struct RewindBody {
    /// Step to go back before: its checkpoint is restored and it runs again.
    step: StepId,
    /// Go back although other executions work on the same branch (their work on it
    /// is lost too).
    #[serde(default)]
    force: bool,
}

/// "Go back before step X" (§8): restores the checkpoint taken before X, then runs
/// again from X. The journal keeps everything that happened before.
pub async fn rewind(
    State(state): State<AppState>,
    Path(execution): Path<String>,
    ApiJson(body): ApiJson<RewindBody>,
) -> ApiResult<Json<ExecutionView>> {
    let core = &state.core;
    let id = execution_id(execution);
    checked_ref(core, &id)?;
    core.engine
        .rewind(&id, &body.step, body.force)
        .map_err(|e| control_error(&id, e))?;
    current(core, &id)
}

#[derive(Serialize)]
pub struct AgentView {
    #[serde(flatten)]
    info: AgentInfo,
    /// Harness of the agent in the frozen configuration (`claude`, `codex`…), when found.
    harness: Option<String>,
    /// When the agent last did something (message, tool call or result, turn end, error,
    /// status change), from the journal; `null` before its first event.
    last_activity_at: Option<jiff::Timestamp>,
    /// What its events show of its work.
    pulse: AgentPulse,
    /// What other agents expect from it, or expected when it ended.
    requests: RequestCount,
    /// The files another agent at work changes too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    shared_files: Vec<SharedFile>,
    /// What it is known to wait for.
    #[serde(skip_serializing_if = "Option::is_none")]
    wait: Option<AgentWait>,
}

#[derive(Serialize)]
pub struct AgentsView {
    execution: ExecutionId,
    /// The execution runs in this service process (the lanes then come from memory).
    live: bool,
    agents: Vec<AgentView>,
    /// The account of each harness its agents worked with.
    accounts: AccountsInUse,
}

/// Agents of an execution (the cockpit lanes): step agents, supervisors and their
/// sub-agents, with their status. A live execution answers from memory; an ended or
/// restarted one, from its journal (agents still `queued`/`running` there never finished:
/// they are reported `failed`).
pub async fn agents(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<AgentsView>> {
    Ok(Json(agents_view(&state.core, &execution_id(execution))?))
}

pub(crate) fn agents_view(core: &Core, id: &ExecutionId) -> ApiResult<AgentsView> {
    let (_, st) = lookup(core, id)?;
    let live = core.engine.open_executions().contains(id);
    Ok(project_agents(
        id,
        &st,
        live.then(|| core.engine.agents(id)),
    ))
}

pub(super) fn project_agents(
    id: &ExecutionId,
    st: &ExecutionState,
    current: Option<Vec<AgentInfo>>,
) -> AgentsView {
    let live = current.is_some();
    let mut agents = if let Some(mut agents) = current {
        // A resumed execution keeps the lanes of its runs before the interruption.
        for old in past_agents(st) {
            if !agents.iter().any(|a| a.id == old.id) {
                agents.push(old);
            }
        }
        agents
    } else {
        past_agents(st)
    };
    // Supervisors before their sub-agents, then by step and name.
    agents.sort_by(|a, b| {
        let rank = |i: &AgentInfo| (i.role == Role::SubAgent) as u8;
        (a.step.as_str(), rank(a), a.name.as_str()).cmp(&(
            b.step.as_str(),
            rank(b),
            b.name.as_str(),
        ))
    });
    AgentsView {
        execution: id.clone(),
        live,
        accounts: st.accounts.clone(),
        agents: agents
            .into_iter()
            .map(|info| {
                let track = st.agents.get(info.id.as_str());
                let pulse = track.map(|t| t.pulse.clone()).unwrap_or_default();
                AgentView {
                    harness: track
                        .and_then(|t| t.harness)
                        .map(|h| h.to_string())
                        .or_else(|| harness_of(&st.resolved_config, &info.name)),
                    last_activity_at: pulse.seen_at,
                    wait: st.agent_wait(info.id.as_str()).filter(|_| live),
                    pulse,
                    requests: st.requests_to(info.id.as_str()),
                    shared_files: if live {
                        st.shared_files(info.id.as_str())
                    } else {
                        Vec::new()
                    },
                    info,
                }
            })
            .collect(),
    }
}

/// The lanes of an execution that does not run in this process, as its journal left them.
fn past_agents(st: &ExecutionState) -> Vec<AgentInfo> {
    let mut lanes: Vec<_> = st.agents.iter().collect();
    // `dev-10` after `dev-2`.
    lanes.sort_by_key(|(id, _)| (id.len(), id.as_str()));
    lanes
        .into_iter()
        .map(|(id, lane)| AgentInfo {
            id: id.clone().into(),
            name: lane.name.clone(),
            step: lane.step.clone(),
            role: lane.role,
            status: match lane.status {
                live if live.is_live() => AgentStatus::Failed,
                done => done,
            },
            repo: lane.repo.clone(),
            parent: lane.parent.clone().map(Into::into),
            label: lane.label.clone(),
            worktree: lane.worktree.clone(),
            progress: lane.progress.clone(),
        })
        .collect()
}

/// Harness of the agent `name` in a frozen configuration: the first object with that
/// `name` and a `harness`.
fn harness_of(config: &serde_json::Value, name: &str) -> Option<String> {
    match config {
        serde_json::Value::Object(map) => {
            if map.get("name").and_then(|n| n.as_str()) == Some(name)
                && let Some(h) = map.get("harness").and_then(|h| h.as_str())
            {
                return Some(h.to_owned());
            }
            map.values().find_map(|v| harness_of(v, name))
        }
        serde_json::Value::Array(items) => items.iter().find_map(|v| harness_of(v, name)),
        _ => None,
    }
}

#[derive(Serialize)]
pub struct HarnessUsageView {
    /// `claude`, `codex`, or `claude/work` for a named account.
    quota: String,
    harness: String,
    account: Option<String>,
    /// Agents working now.
    running: usize,
    /// Agents waiting on a human or a sub-agent (their slot is free).
    waiting: usize,
    /// Agents waiting for a slot.
    queued: usize,
    /// `null` = no limit.
    limit: Option<usize>,
    /// Quota exhausted: nothing starts on it until it comes back.
    paused: bool,
}

#[derive(Serialize)]
pub struct HarnessesView {
    /// Total limit of working agents; `null` = no limit.
    total_limit: Option<usize>,
    running: usize,
    harnesses: Vec<HarnessUsageView>,
    /// With `?check=true`: is each harness installed, which version, logged in.
    #[serde(skip_serializing_if = "Option::is_none")]
    health: Option<Vec<honeypot_harness::doctor::HarnessHealth>>,
}

/// "Retry now" on a quota the harness reported exhausted (§4): the quota `claude` or
/// `claude/work` comes back at once, and the agents waiting on it start again. When it is
/// still exhausted, the next agent turn pauses it again. Returns the harnesses view.
pub async fn retry_quota(
    State(state): State<AppState>,
    Path(quota): Path<String>,
) -> ApiResult<Json<HarnessesView>> {
    let (harness, account) = match quota.split_once('/') {
        Some((h, a)) => (h, Some(a)),
        None => (quota.as_str(), None),
    };
    let kind: HarnessKind = serde_json::from_value(serde_json::Value::String(harness.to_owned()))
        .map_err(|_| {
        ApiError::not_found("unknown_harness", format!("no harness {harness:?}"))
    })?;
    match account.filter(|a| !a.is_empty()) {
        None => state.core.engine.restore_quota(kind),
        Some(account) => state
            .core
            .engine
            .restore_account(&QuotaKey::account(kind, account)),
    }
    Ok(harnesses(State(state), ApiQuery(HarnessesQuery::default())).await)
}

#[derive(Deserialize, Default)]
pub struct HarnessesQuery {
    #[serde(default)]
    check: bool,
}

/// Use of each harness by the global scheduler (§4): the header counters. With
/// `?check=true`, also their health (no LLM call).
pub async fn harnesses(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<HarnessesQuery>,
) -> Json<HarnessesView> {
    let health = if query.check {
        Some(super::settings::harness_health().await)
    } else {
        None
    };
    let scheduler = state.core.engine.scheduler();
    let (total_limit, running, usage) =
        scheduler.inspect(|s| (s.limits().total, s.running_total(), s.quota_usage()));
    Json(HarnessesView {
        total_limit,
        running,
        harnesses: usage
            .into_iter()
            .map(|u| HarnessUsageView {
                quota: u.quota.to_string(),
                harness: u.quota.harness.to_string(),
                account: u.quota.account.clone(),
                running: u.running,
                waiting: u.waiting,
                queued: u.queued,
                limit: u.limit,
                paused: u.paused,
            })
            .collect(),
        health,
    })
}
