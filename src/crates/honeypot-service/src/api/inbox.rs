//! The inbox: everything that waits for a human, across executions (spec §8, §13).
//!
//! Questions, review gates, loops at their maximum, step failures and permission
//! requests come from the live executions; task proposals from the agents
//! (`propose_task`) are kept in memory until accepted or dismissed.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::{ExecutionState, PendingKind};
use honeypot_core::{
    ExecutionId, HumanAnswer, PermissionDecision, ProjectEvent, ProjectId, RequestId, StepId,
    TaskId,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ApiJson, execution_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

#[derive(Serialize)]
pub struct PendingView {
    request: RequestId,
    step: StepId,
    /// `review`, `question`, `ask_human`, `loop_max`, `step_failure` or `permission`.
    kind: String,
    prompt: Option<String>,
    agent: Option<String>,
    tool: Option<String>,
    input: Option<Value>,
    seq: u64,
    requested_at: Timestamp,
}

fn snake<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn pending_views(state: &ExecutionState) -> Vec<PendingView> {
    let mut views: Vec<PendingView> = state
        .pending
        .iter()
        .map(|(request, p)| {
            let (kind, prompt, agent, tool, input) = match &p.kind {
                PendingKind::Human { kind, prompt } => {
                    (snake(kind), Some(prompt.clone()), None, None, None)
                }
                PendingKind::Permission { agent, tool, input } => (
                    "permission".to_owned(),
                    None,
                    Some(agent.clone()),
                    Some(tool.clone()),
                    Some(input.clone()),
                ),
            };
            PendingView {
                request: request.clone(),
                step: p.step.clone(),
                kind,
                prompt,
                agent,
                tool,
                input,
                seq: p.seq,
                requested_at: p.requested_at,
            }
        })
        .collect();
    views.sort_by_key(|v| v.seq);
    views
}

#[derive(Serialize)]
struct InboxItem {
    #[serde(flatten)]
    pending: PendingView,
    execution: ExecutionId,
    project: ProjectId,
    task: TaskId,
    task_title: Option<String>,
}

pub async fn list(State(state): State<AppState>) -> Json<Value> {
    let core = &state.core;
    let mut items = Vec::new();
    for id in core.engine.live_executions() {
        let (Some(exec), Some(st)) = (core.exec_ref(&id), core.engine.state(&id)) else {
            continue;
        };
        let title = core
            .project_state(&exec.project)
            .ok()
            .and_then(|p| p.tasks.get(&exec.task).map(|t| t.title.clone()));
        for pending in pending_views(&st) {
            items.push(InboxItem {
                pending,
                execution: id.clone(),
                project: exec.project.clone(),
                task: exec.task.clone(),
                task_title: title.clone(),
            });
        }
    }
    items.sort_by_key(|i| i.pending.requested_at);
    Json(json!({ "items": items, "proposals": core.proposals() }))
}

/// Answer to a human request (`{"kind": "approve" | "reject" | ...}`) or to a
/// permission request (`{"decision": "allow_once" | "allow_always_project" | "allow_always_agent" | "deny"}`).
#[derive(Deserialize)]
#[serde(untagged)]
pub enum AnswerBody {
    Human(HumanAnswer),
    Permission { decision: PermissionDecision },
}

fn answer_in(
    core: &Core,
    execution: &ExecutionId,
    request: &RequestId,
    body: AnswerBody,
) -> ApiResult<()> {
    let state = core.engine.state(execution).ok_or_else(|| {
        ApiError::conflict(
            "not_running",
            format!("execution {execution} is not running"),
        )
    })?;
    let pending = state.pending.get(request).ok_or_else(|| {
        ApiError::not_found("unknown_request", format!("no pending request {request}"))
    })?;
    match (&pending.kind, body) {
        (PendingKind::Human { .. }, AnswerBody::Human(answer)) => {
            core.engine.answer_human(execution, request, answer)?;
        }
        (PendingKind::Permission { .. }, AnswerBody::Permission { decision }) => {
            core.engine
                .answer_permission(execution, request, decision)?;
        }
        _ => {
            return Err(ApiError::invalid(
                "wrong_answer_kind",
                format!("request {request} does not take this kind of answer"),
            ));
        }
    }
    Ok(())
}

pub async fn answer_in_execution(
    State(state): State<AppState>,
    Path((execution, request)): Path<(String, String)>,
    ApiJson(body): ApiJson<AnswerBody>,
) -> ApiResult<StatusCode> {
    answer_in(
        &state.core,
        &execution_id(execution),
        &RequestId::from(request),
        body,
    )?;
    Ok(StatusCode::NO_CONTENT)
}

/// Answers a request without knowing its execution.
pub async fn answer(
    State(state): State<AppState>,
    Path(request): Path<String>,
    ApiJson(body): ApiJson<AnswerBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let request = RequestId::from(request);
    let execution = core
        .engine
        .live_executions()
        .into_iter()
        .find(|id| {
            core.engine
                .state(id)
                .is_some_and(|s| s.pending.contains_key(&request))
        })
        .ok_or_else(|| {
            ApiError::not_found("unknown_request", format!("no pending request {request}"))
        })?;
    answer_in(core, &execution, &request, body)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Turns a proposal of an agent into a task of its project.
pub async fn accept_proposal(
    State(state): State<AppState>,
    Path(proposal): Path<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let core = &state.core;
    let stored = core.take_proposal(&proposal).ok_or_else(|| {
        ApiError::not_found("unknown_proposal", format!("no proposal {proposal}"))
    })?;
    let task = TaskId::new();
    core.append_project(
        &stored.project,
        ProjectEvent::TaskCreated {
            task: task.clone(),
            title: stored.proposal.title,
            description: stored.proposal.description,
            success_criteria: stored.proposal.success_criteria,
            ticket_url: None,
            external_content: false,
        },
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "task": task, "project": stored.project })),
    ))
}

pub async fn dismiss_proposal(
    State(state): State<AppState>,
    Path(proposal): Path<String>,
) -> ApiResult<StatusCode> {
    state.core.take_proposal(&proposal).ok_or_else(|| {
        ApiError::not_found("unknown_proposal", format!("no proposal {proposal}"))
    })?;
    Ok(StatusCode::NO_CONTENT)
}
