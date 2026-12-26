//! "Ask for corrections": the points to do again with their notes, those kept for the review,
//! the comments and the message leave in one answer, or nothing does.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_config::ResolvedOrchestration;
use honeypot_config::model::OnReject;
use honeypot_config::resolve::ResolvedStep;
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::{
    ExecutionState, PointState, TaskPoint, TaskRecord, points_for_agent,
};
use honeypot_core::review_guide::points_of;
use honeypot_core::{
    ExecutionId, ExecutionStatus, HumanAnswer, OpenChoice, OpenPoints, PointPromise, PointsTo,
    RequestId, TaskId,
};
use serde::Deserialize;

use super::carried::{promise, rewrite};
use super::sending::{announce, closed};
use super::{can_leave, chosen, give_to_lead, locked, state_of, with_promised, write_after};
use crate::AppState;
use crate::api::ApiJson;
use crate::api::review::Words;
use crate::api::review::decision::{Review, judged};
use crate::api::tasks::{TaskPath, unknown_task};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct ReviewPoints {
    request: RequestId,
    /// Absent: every point of the run the human wants done again.
    #[serde(default)]
    points: Option<Vec<u64>>,
    /// What the agent reads. Empty: made of the message and the comments.
    #[serde(default)]
    comment: String,
    #[serde(flatten)]
    words: Words,
    #[serde(default)]
    device: Option<DeviceRef>,
}

/// `POST /tasks/{t}/points/review`. The points the human did not look at stay to check.
pub async fn review(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ReviewPoints>,
) -> ApiResult<StatusCode> {
    let sent = locked(&state, path, move |core, task, record| {
        let (run, state) = asking(core, record, &body.request)?;
        let review = Review {
            task,
            run: &run,
            request: &body.request,
        };
        let ids = body.points.unwrap_or_else(|| to_redo(core, record, &run));
        let ids = with_promised(core, record, &ids, PointPromise::Review);
        let points = match ids.is_empty() {
            true => Vec::new(),
            false => chosen(core, record, &ids)?,
        };
        check_corrects(&state, &body.request)?;
        let text = match body.comment.trim().is_empty() {
            true => body.words.text(core),
            false => body.comment,
        };
        if points.is_empty() && text.trim().is_empty() {
            return Err(ApiError::invalid(
                "invalid_points",
                "nothing to correct: no point, no comment and no message",
            ));
        }
        let ids = points.iter().map(|p| p.id).collect();
        send(
            core,
            review,
            (&points, ids),
            text,
            None,
            (body.words, body.device),
        )
    });
    sent.await.map(|()| StatusCode::NO_CONTENT)
}

/// The run that waits for this review.
fn asking(
    core: &Core,
    record: &TaskRecord,
    request: &RequestId,
) -> ApiResult<(ExecutionId, ExecutionState)> {
    let mut runs = record.executions.iter();
    let found = runs.find_map(|run| {
        let state = core.engine.state(&run.execution)?;
        let status = state.pending.get(request)?.kind.waiting_status();
        (status == ExecutionStatus::WaitingReview).then(|| (run.execution.clone(), state))
    });
    found.ok_or_else(|| ApiError::conflict("unknown_request", "this review is no longer waiting"))
}

/// The review `run` waits for, when a refusal has the work corrected.
pub(in crate::api) fn correcting_gate(core: &Core, run: &ExecutionId) -> Option<RequestId> {
    let state = core.engine.state(run)?;
    let mut waiting = state.pending.iter();
    let (request, _) = waiting.find(|(request, pending)| {
        pending.kind.waiting_status() == ExecutionStatus::WaitingReview
            && check_corrects(&state, request).is_ok()
    })?;
    Some(request.clone())
}

/// Asks for corrections with these points, and those promised for the review. The caller holds
/// the gate of the task. A review draft of the human stays as it is.
pub(in crate::api) fn refuse_with(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    (run, request): (&ExecutionId, &RequestId),
    ids: &[u64],
) -> ApiResult<()> {
    let ids = with_promised(core, record, ids, PointPromise::Review);
    let points = chosen(core, record, &ids)?;
    let ids = points.iter().map(|p| p.id).collect();
    let review = Review { task, run, request };
    let words = (Words::default(), None);
    send(core, review, (&points, ids), String::new(), None, words)
}

fn to_redo(core: &Core, record: &TaskRecord, run: &ExecutionId) -> Vec<u64> {
    let refused = |p: &&TaskPoint| p.opinion().is_some_and(|o| !o.good) && can_leave(core, p);
    let points = points_of(record, run).into_iter().filter(refused);
    points.map(|p| p.id).collect()
}

/// An approval that sends the open points back: the answer asks for corrections, with these
/// points only. The caller holds the gate of the task.
pub(in crate::api) fn send_back(
    core: &Core,
    review: Review<'_>,
    open: Vec<u64>,
    words: Words,
    device: Option<DeviceRef>,
) -> ApiResult<()> {
    let state = core
        .engine
        .state(review.run)
        .ok_or_else(|| ApiError::conflict("unknown_request", "this review is no longer waiting"))?;
    check_corrects(&state, review.request)?;
    let task = review.task;
    // Before anything leaves its message: a refusal changes nothing.
    let _ = words.draft(core, task)?;
    let withdrawn = withdraw_unread(core, task, &open)?;
    let sent = send_open(core, review, open, words, device);
    if sent.is_err() && !withdrawn.is_empty() {
        give_again(core, task, &withdrawn);
    }
    sent
}

/// Takes the points no agent read yet out of their messages: the corrections bring them, and an
/// agent does not get them twice. They are promised to the next batch first: when the corrections
/// do not leave, they do all the same.
fn withdraw_unread(core: &Core, task: &TaskId, open: &[u64]) -> ApiResult<Vec<u64>> {
    let mut withdrawn = Vec::new();
    for id in open {
        // The messages change one after the other.
        let board = core.board();
        let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        let point = record.point(*id);
        let Some(point) = point.filter(|p| state_of(core, p) == PointState::Sent) else {
            continue;
        };
        let next = Some(PointPromise::NextBatch);
        promise(core, task, vec![point.id], next)?;
        if !rewrite(core, task, record, point, None)? {
            // Read after all.
            promise(core, task, vec![point.id], None)?;
            continue;
        }
        let board = core.board();
        let now = board.tasks.get(task).and_then(|r| r.point(point.id));
        if now.is_some_and(|now| now.promised != next) {
            promise(core, task, vec![point.id], next)?;
        }
        withdrawn.push(point.id);
    }
    Ok(withdrawn)
}

/// The corrections did not leave: an agent at work gets the points back at once, else they wait
/// for the next batch.
fn give_again(core: &Core, task: &TaskId, ids: &[u64]) {
    let board = core.board();
    let Some(record) = board.tasks.get(task) else {
        return;
    };
    if let Err(e) = give_to_lead(core, task, record, ids) {
        tracing::warn!(task = %task, error = %e.message, "points wait for the next batch");
    }
}

fn send_open(
    core: &Core,
    review: Review<'_>,
    open: Vec<u64>,
    words: Words,
    device: Option<DeviceRef>,
) -> ApiResult<()> {
    let task = review.task;
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let points: Vec<&TaskPoint> = open.iter().filter_map(|id| record.point(*id)).collect();
    // An agent of the run is still on the others: they are asked in the same words, and their
    // round goes on.
    let leave = points.iter().filter(|p| can_leave(core, p));
    let leave = leave.map(|p| p.id).collect();
    let text = words.text(core);
    let chosen = OpenPoints {
        choice: OpenChoice::SendBack,
        points: open,
    };
    send(
        core,
        review,
        (&points, leave),
        text,
        Some(chosen),
        (words, device),
    )
}

/// `points` are in the words of the answer; `ids`, some of them, start a round.
fn send(
    core: &Core,
    review: Review<'_>,
    (points, ids): (&[&TaskPoint], Vec<u64>),
    mut feedback: String,
    open: Option<OpenPoints>,
    (words, device): (Words, Option<DeviceRef>),
) -> ApiResult<()> {
    let Review { task, run, request } = review;
    if !points.is_empty() {
        // The step that corrects copies the pictures its feedback names: their links stay.
        write_after(&mut feedback, &points_for_agent(points));
    }
    let draft = words.draft(core, task)?;
    let words = words.into_review(judged(core, review)?, open);
    let intent = match ids.is_empty() {
        true => None,
        false => {
            let to = PointsTo::Review {
                execution: run.clone(),
                request: request.clone(),
            };
            Some(announce(core, task, ids, to)?)
        }
    };
    let answer = HumanAnswer::Reject { feedback };
    let answered = core
        .engine
        .answer_gate_from(run, request, answer, words, device);
    if let Some(intent) = intent {
        closed(core, task, &intent, answered.is_ok().then_some(run));
    }
    answered?;
    draft.sent(core, task);
    Ok(())
}

/// A gate with the default reject policy cancels its run. A point batch promises corrections, so
/// never consume that decision or mark the points sent there.
fn check_corrects(state: &ExecutionState, request: &RequestId) -> ApiResult<()> {
    let plan = serde_json::from_value::<ResolvedOrchestration>(state.resolved_config.clone());
    let corrects = state.pending.get(request).is_some_and(|pending| {
        plan.is_ok_and(|plan| can_correct(&plan.root.steps, pending.step.as_str()))
    });
    match corrects {
        true => Ok(()),
        false => Err(ApiError::conflict(
            "review_stops",
            "this gate has no correction step",
        )),
    }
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
