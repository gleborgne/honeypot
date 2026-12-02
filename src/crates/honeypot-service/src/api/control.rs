//! Human control of a running execution (spec §8): pause / resume, cancel the current
//! step, go back before a step. Also what the cockpit shows next to it: the agents
//! (lanes), the scratchpad, the use of each harness.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use honeypot_core::{ExecutionId, StepId};
use honeypot_engine::EngineError;
use honeypot_engine::tools::{AgentInfo, AgentStatus, Role};
use serde::{Deserialize, Serialize};

use super::executions::{ExecutionView, lookup, view};
use super::{ApiJson, ApiQuery, execution_id};
use crate::AppState;
use crate::core::Core;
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
    lookup(core, &id)?;
    core.engine.pause(&id).map_err(|e| control_error(&id, e))?;
    current(core, &id)
}

pub async fn resume(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<ExecutionView>> {
    let core = &state.core;
    let id = execution_id(execution);
    lookup(core, &id)?;
    core.engine.resume(&id).map_err(|e| control_error(&id, e))?;
    current(core, &id)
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
    lookup(core, &id)?;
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
    lookup(core, &id)?;
    core.engine
        .rewind(&id, &body.step, body.force)
        .map_err(|e| control_error(&id, e))?;
    current(core, &id)
}

/// Scratchpad of the execution (`scratchpad_write` with `scope: execution`), as text.
/// Empty while no agent wrote in it.
pub async fn scratchpad(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Response> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, _) = lookup(core, &id)?;
    let path = core
        .layout
        .execution_dir(&exec.project, &id)
        .join("scratchpad.md");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(ApiError::internal(e)),
    };
    let mut response = text.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    Ok(response)
}

#[derive(Serialize)]
pub struct AgentView {
    #[serde(flatten)]
    info: AgentInfo,
    /// Harness of the agent in the frozen configuration (`claude`, `codex`…), when found.
    harness: Option<String>,
}

#[derive(Serialize)]
pub struct AgentsView {
    execution: ExecutionId,
    /// The execution runs in this service process (the lanes then come from memory).
    live: bool,
    agents: Vec<AgentView>,
}

/// Agents of an execution (the cockpit lanes): step agents, supervisors and their
/// sub-agents, with their status. A live execution answers from memory; an ended or
/// restarted one, from its journal (agents still `queued`/`running` there never finished:
/// they are reported `failed`).
pub async fn agents(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<AgentsView>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (_, st) = lookup(core, &id)?;
    let live = core.engine.live_executions().contains(&id);
    let mut agents: Vec<AgentInfo> = if live {
        core.engine.agents(&id)
    } else {
        journal_agents(core, &id)?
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
    Ok(Json(AgentsView {
        execution: id,
        live,
        agents: agents
            .into_iter()
            .map(|info| AgentView {
                harness: harness_of(&st.resolved_config, &info.name),
                info,
            })
            .collect(),
    }))
}

/// The lanes of an execution that does not run in this process, from its journal.
fn journal_agents(core: &Core, id: &ExecutionId) -> ApiResult<Vec<AgentInfo>> {
    let exec = core
        .exec_ref(id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    let path = core.layout.execution_events(&exec.project, id);
    let events = honeypot_store::read_from::<honeypot_core::ExecutionEvent>(path, 1)?;
    Ok(honeypot_core::projection::lanes(&events)
        .into_iter()
        .map(|lane| AgentInfo {
            id: lane.id.into(),
            name: lane.name,
            step: lane.step,
            role: lane.role,
            status: match lane.status {
                AgentStatus::Queued | AgentStatus::Running => AgentStatus::Failed,
                done => done,
            },
            repo: lane.repo,
            parent: lane.parent.map(Into::into),
        })
        .collect())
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
