//! Human additions stay on a task until an explicit launch or review uses them.
use super::{
    ApiJson,
    tasks::{TaskPath, unknown_task},
};
use crate::{
    AppState,
    core::Core,
    error::{ApiError, ApiResult},
};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_config::{ResolvedOrchestration, model::OnReject, resolve::ResolvedStep};
use honeypot_core::projection::{TaskPoint, TaskRecord};
use honeypot_core::{
    ExecutionId, ExecutionStatus, HumanAnswer, PointsTo, RequestId, TaskEvent, TaskId,
};
use serde::Deserialize;

mod sending;

pub(crate) use sending::settle_all;
pub(super) use sending::{announce, closed, settle};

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
    settle(core, &path.task)?;
    path.find(&*path.board(core)?)?;
    add_one(core, &path.task, body.text, body.review, body.replaces)?;
    Ok(StatusCode::CREATED)
}

/// Adds a point, for a caller that holds the gate of the task and settled what was on its way.
/// Returns its id.
pub(super) fn add_one(
    core: &Core,
    task: &TaskId,
    text: String,
    review: bool,
    replaces: Option<u64>,
) -> ApiResult<u64> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    if record.is_closed() {
        return Err(ApiError::conflict("task_closed", "reopen the task first"));
    }
    if text.trim().is_empty() {
        return Err(ApiError::invalid(
            "empty_point",
            "a point needs text or an image",
        ));
    }
    let replaces = match replaces {
        Some(id) => Some(pending(record, id)?.id),
        None => None,
    };
    let added = TaskEvent::PointAdded {
        text,
        review,
        replaces,
    };
    let added = core.append_task(task, added)?;
    Ok(replaces.unwrap_or(added.seq))
}

/// Removes a point nobody took yet. The caller is as for [`add_one`].
pub(super) fn take_back(core: &Core, task: &TaskId, id: u64) -> ApiResult<()> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let id = pending(record, id)?.id;
    core.append_task(task, TaskEvent::PointRemoved { id })?;
    Ok(())
}

/// The point `id` names, by any of its ids, while nothing took it.
fn pending(record: &TaskRecord, id: u64) -> ApiResult<&TaskPoint> {
    record
        .point(id)
        .filter(|p| p.is_waiting())
        .ok_or_else(|| ApiError::conflict("stale_points", "the selected points have changed"))
}

/// A point as agents read it, in a request or in a correction.
fn block(point: &TaskPoint) -> String {
    format!("\n\n### #{}\n\n{}", point.id, point.text)
}

/// Compose from the journal under the task gate. Never accept points already sent, nor the same
/// one twice. Returns their first ids.
pub(super) fn append(record: &TaskRecord, ids: &[u64], text: &mut String) -> ApiResult<Vec<u64>> {
    if ids.is_empty() || ids.len() > record.points.len() {
        return Err(ApiError::invalid(
            "invalid_points",
            "invalid point selection",
        ));
    }
    let first = record.point_ids(ids);
    if first.len() < ids.len() {
        return Err(ApiError::invalid("invalid_points", "duplicate point"));
    }
    for &id in &first {
        text.push_str(&block(pending(record, id)?));
    }
    Ok(first)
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
    settle(core, &path.task)?;
    let board = path.board(core)?;
    let record = path.find(&board)?;
    let mut feedback = body.comment;
    let points = append(record, &body.points, &mut feedback)?;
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
    let run = &execution.execution;
    let to = PointsTo::Review {
        execution: run.clone(),
        request: body.request.clone(),
    };
    let intent = announce(core, &path.task, points, to)?;
    let answered = core.engine.answer_gate(
        run,
        &body.request,
        HumanAnswer::Reject { feedback },
        body.words.into(),
    );
    closed(core, &path.task, &intent, answered.is_ok().then_some(run));
    answered?;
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

/// What this run was given, for an agent that resumes: the points still open in full, and one line
/// for the others, so that nobody does them again.
pub(super) fn restore(record: &TaskRecord, execution: &ExecutionId, text: &mut String) {
    let sent = record.points.iter();
    let sent = sent.filter(|p| p.submitted.as_ref() == Some(execution));
    let (handled, open): (Vec<&TaskPoint>, Vec<_>) = sent.partition(|p| p.item.status.is_handled());
    if !handled.is_empty() {
        let ids: Vec<String> = handled.iter().map(|p| format!("#{}", p.id)).collect();
        text.push_str(&format!("\n\nPoints already handled: {}.", ids.join(", ")));
    }
    for point in open {
        text.push_str(&block(point));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::projection::{Projection, TASK_POINTS, TaskState};
    use honeypot_core::{Actor, EventEnvelope, ItemStatus};

    #[test]
    fn a_run_that_resumes_reads_the_open_points_and_the_ids_of_the_others() {
        let added = |text: &str| TaskEvent::PointAdded {
            text: text.into(),
            review: false,
            replaces: None,
        };
        let status = |item: &str, status| TaskEvent::ItemUpdated {
            document: TASK_POINTS.into(),
            item: item.into(),
            status,
            by: Actor::Human,
            note: None,
            agent: None,
        };
        let sent = |ids: Vec<u64>, run: &str| TaskEvent::PointsSubmitted {
            ids,
            execution: run.into(),
            sending: None,
            settles: None,
        };
        let events = [
            TaskEvent::TaskCreated {
                task: "t".into(),
                title: "Task".into(),
                projects: vec![],
                groups: vec![],
                description: String::new(),
                success_criteria: vec![],
                ticket_url: None,
                external_content: false,
            },
            added("Long menu text"),
            added("Logo"),
            added("Prices"),
            added("Footer"),
            added("Sent elsewhere"),
            sent(vec![2, 3, 4, 5], "run"),
            sent(vec![6], "other"),
            status("2", ItemStatus::Done),
            status("3", ItemStatus::Doing),
            status("5", ItemStatus::Dropped),
        ];
        let mut state = TaskState::default();
        for (seq, event) in (1..).zip(events) {
            state.apply(&EventEnvelope {
                v: 1,
                seq,
                ts: "2026-12-01T08:00:00Z".parse().unwrap(),
                event,
            });
        }
        let mut record = state.record.unwrap();
        let mut text = "Request.".to_owned();
        restore(&record, &"run".into(), &mut text);
        assert_eq!(
            text,
            "Request.\n\nPoints already handled: #2, #5.\n\n### #3\n\nLogo\n\n### #4\n\nPrices"
        );

        // Nothing to say about points nobody handled, nor when none was sent.
        record.points.retain(|p| p.id == 4);
        let mut text = String::new();
        restore(&record, &"run".into(), &mut text);
        assert_eq!(text, "\n\n### #4\n\nPrices");
        let mut text = String::new();
        restore(&record, &"unknown".into(), &mut text);
        assert_eq!(text, "");
    }
}
