//! Human additions stay on a task until an explicit launch or review uses them.
use super::{ApiJson, tasks::TaskPath};
use crate::{
    AppState,
    core::Core,
    error::{ApiError, ApiResult},
};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_config::{ResolvedOrchestration, model::OnReject, resolve::ResolvedStep};
use honeypot_core::projection::TaskRecord;
use honeypot_core::{ExecutionId, ExecutionStatus, HumanAnswer, RequestId, TaskEvent, TaskId};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct AddPoint {
    text: String,
    review: bool,
    replaces: Option<u64>,
}

pub async fn add(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<AddPoint>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let runtime = core.task(&path.task)?;
    let _guard = runtime.gate.lock().await;
    let board = path.board(core)?;
    let record = path.find(&board)?;
    if record.is_closed() {
        return Err(ApiError::conflict("task_closed", "reopen the task first"));
    }
    if body.text.trim().is_empty() {
        return Err(ApiError::invalid(
            "empty_point",
            "a point needs text or an image",
        ));
    }
    if let Some(id) = body.replaces {
        pending(record, id)?;
    }
    core.append_task(
        &path.task,
        TaskEvent::PointAdded {
            text: body.text,
            review: body.review,
            replaces: body.replaces,
        },
    )?;
    Ok(StatusCode::CREATED)
}
fn pending(record: &TaskRecord, id: u64) -> ApiResult<&str> {
    record
        .points
        .iter()
        .find(|p| p.id == id && p.submitted.is_none())
        .map(|p| p.text.as_str())
        .ok_or_else(|| ApiError::conflict("stale_points", "the selected points have changed"))
}

/// Compose from the journal under the task gate. Never accept stale or duplicate revisions.
pub(super) fn append(record: &TaskRecord, ids: &[u64], text: &mut String) -> ApiResult<()> {
    if ids.is_empty() || ids.len() > record.points.len() {
        return Err(ApiError::invalid(
            "invalid_points",
            "invalid point selection",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for &id in ids {
        if !seen.insert(id) {
            return Err(ApiError::invalid("invalid_points", "duplicate point"));
        }
        let point = pending(record, id)?;
        text.push_str(&format!("\n\n### #{id}\n\n{point}"));
    }
    Ok(())
}
pub(super) fn submitted(
    core: &Core,
    task: &TaskId,
    ids: Vec<u64>,
    execution: ExecutionId,
) -> ApiResult<()> {
    core.append_task(task, TaskEvent::PointsSubmitted { ids, execution })?;
    Ok(())
}
#[derive(Deserialize)]
pub struct ReviewPoints {
    request: RequestId,
    points: Vec<u64>,
    comment: String,
    #[serde(flatten)]
    words: super::review::Words,
}
pub async fn review(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ReviewPoints>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let runtime = core.task(&path.task)?;
    let _guard = runtime.gate.lock().await;
    let board = path.board(core)?;
    let record = path.find(&board)?;
    let mut feedback = body.comment;
    append(record, &body.points, &mut feedback)?;
    let execution = record
        .executions
        .iter()
        .find(|run| {
            core.engine.state(&run.execution).and_then(|s| {
                s.pending
                    .get(&body.request)
                    .map(|p| p.kind.waiting_status())
            }) == Some(ExecutionStatus::WaitingReview)
        })
        .ok_or_else(|| ApiError::conflict("unknown_request", "this review is no longer waiting"))?;
    // A gate with the default reject policy cancels its run. A point batch promises
    // corrections, so never consume that decision or mark the points sent there.
    let can_retry = core.engine.state(&execution.execution).is_some_and(|s| {
        s.pending.get(&body.request).is_some_and(|pending| {
            serde_json::from_value::<ResolvedOrchestration>(s.resolved_config.clone())
                .is_ok_and(|plan| can_correct(&plan.root.steps, pending.step.as_str()))
        })
    });
    if !can_retry {
        return Err(ApiError::conflict(
            "review_stops",
            "this gate has no correction step",
        ));
    }
    core.engine.answer_gate(
        &execution.execution,
        &body.request,
        HumanAnswer::Reject { feedback },
        body.words.into(),
    )?;
    submitted(core, &path.task, body.points, execution.execution.clone())?;
    Ok(StatusCode::NO_CONTENT)
}

fn can_correct(steps: &[ResolvedStep], path: &str) -> bool {
    steps.iter().any(|step| match step {
        ResolvedStep::HumanGate(gate) => {
            gate.id == path && matches!(gate.on_reject, OnReject::Goto(_))
        }
        ResolvedStep::Loop(inner) => can_correct(&inner.steps, path),
        ResolvedStep::Orchestration(sub) => path
            .strip_prefix(&sub.id)
            .and_then(|s| s.strip_prefix('.'))
            .is_some_and(|rest| can_correct(&sub.scope.steps, rest)),
        _ => false,
    })
}

/// Preserve the additions already entrusted to this run across interruption or continuation.
pub(super) fn restore(record: &TaskRecord, execution: &ExecutionId, text: &mut String) {
    for point in record
        .points
        .iter()
        .filter(|p| p.submitted.as_ref() == Some(execution))
    {
        text.push_str(&format!("\n\n### #{}\n\n{}", point.id, point.text));
    }
}
