//! The points the human adds to a task (spec §8): they stay there until something takes them to an
//! agent, once. The journal says each step; [`honeypot_core::projection::point_state`] says where
//! a point is.
//!
//! Every command holds the gate of the task and first settles what a stop left on its way, so
//! that what it reads is what happened.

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
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use honeypot_config::{ResolvedOrchestration, model::OnReject, resolve::ResolvedStep};
use honeypot_core::projection::{
    PointState, PointView, TaskPoint, TaskRecord, point_state, points_for_agent,
};
use honeypot_core::{
    ExecutionId, ExecutionStatus, HumanAnswer, PointPlace, PointPromise, PointsTo, RequestId,
    TaskEvent, TaskId,
};
use serde::Deserialize;
use std::sync::Arc;

mod carried;
mod commands;
mod send;
mod sending;
mod to_task;

pub(super) use carried::{check_no_points, note_received, on_execution_event, reclaim};
pub(super) use commands::withdraw;
pub(super) use send::with_promised;
pub(crate) use sending::settle_all;
pub(super) use sending::{announce, closed, settle};

pub fn routes() -> Router<AppState> {
    Router::new().nest(
        "/tasks/{task}/points",
        Router::new()
            .route("/", get(list).post(add))
            .route("/review", post(review))
            .route("/route", get(send::route))
            .route("/send", post(send::send))
            .route("/order", put(commands::order))
            .route("/promise", put(commands::promise_all))
            .route("/to-task", post(to_task::to_task))
            .route("/{point}", patch(commands::patch).delete(commands::delete))
            .route("/{point}/take-back", post(commands::take_back))
            .route("/{point}/drop", post(commands::drop_one))
            .route("/{point}/restore", post(commands::restore))
            .route("/{point}/judge", post(commands::judge)),
    )
}

pub(super) fn state_of(core: &Core, point: &TaskPoint) -> PointState {
    point_state(point, |run| {
        core.exec_state(run).is_some_and(|state| state.may_answer())
    })
}

/// It waits for the human to give it to an agent.
pub(super) fn can_leave(core: &Core, point: &TaskPoint) -> bool {
    state_of(core, point).can_leave()
}

pub(super) fn views(core: &Core, record: &TaskRecord) -> Vec<PointView> {
    let points = record.points.iter();
    let view = |point: &TaskPoint| PointView {
        point: point.clone(),
        state: state_of(core, point),
    };
    points.map(view).collect()
}

/// The point as it is now.
pub(super) fn view(core: &Core, task: &TaskId, id: u64) -> ApiResult<PointView> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let point = record.point(id).ok_or_else(|| {
        ApiError::not_found("unknown_point", format!("no point {id} in this task"))
    })?;
    Ok(PointView {
        point: point.clone(),
        state: state_of(core, point),
    })
}

/// Runs `f` with the gate of the task, once what was on its way is settled. To its end, even when
/// whoever asked hangs up.
async fn locked<T: Send + 'static>(
    state: &AppState,
    path: TaskPath,
    f: impl FnOnce(&Core, &TaskId, &TaskRecord) -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let core = Arc::clone(&state.core);
    // It reads the journals of the runs.
    let done = tokio::task::spawn_blocking(move || {
        let runtime = core.task(&path.task)?;
        let _gate = runtime.gate.blocking_lock();
        settle(&core, &path.task)?;
        let board = path.board(&core)?;
        f(&core, &path.task, path.find(&board)?)
    });
    done.await.map_err(ApiError::internal)?
}

/// `GET /tasks/{t}/points`, in the order of the human.
async fn list(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<Vec<PointView>>> {
    let core = &state.core;
    let board = path.board(core)?;
    Ok(Json(views(core, path.find(&board)?)))
}

#[derive(Deserialize)]
pub struct AddPoint {
    text: String,
    /// It leaves with the next review rather than with a launch.
    #[serde(default)]
    review: bool,
    /// The same as `PATCH …/points/{id}`, for the clients that do not know it.
    #[serde(default)]
    replaces: Option<u64>,
    #[serde(default)]
    place: Option<PointPlace>,
}

/// `POST /tasks/{t}/points`.
pub async fn add(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<AddPoint>,
) -> ApiResult<(StatusCode, Json<PointView>)> {
    let added = locked(&state, path, move |core, task, record| {
        let id = match body.replaces {
            Some(id) => {
                let review = Some(body.review);
                commands::edit(core, task, record, id, body.text, review, body.place)?
            }
            None => add_one(core, task, body.text, body.review, body.place)?,
        };
        view(core, task, id)
    });
    added.await.map(|point| (StatusCode::CREATED, Json(point)))
}

/// Adds a point, for a caller that holds the gate of the task and settled what was on its way.
/// Returns its id.
pub(super) fn add_one(
    core: &Core,
    task: &TaskId,
    text: String,
    review: bool,
    place: Option<PointPlace>,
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
    let added = TaskEvent::PointAdded {
        text,
        review,
        replaces: None,
        place: placed(place)?,
    };
    Ok(core.append_task(task, added)?.seq)
}

/// A place the journal can keep.
pub(super) fn placed(place: Option<PointPlace>) -> ApiResult<Option<Box<PointPlace>>> {
    match place {
        None => Ok(None),
        Some(place) => match place.bounded() {
            Some(place) => Ok(Some(Box::new(place))),
            None => Err(ApiError::invalid(
                "invalid_place",
                "the place of the point says nothing",
            )),
        },
    }
}

/// The points `ids` name, when all of them may leave. Never the same one twice.
pub(super) fn chosen<'a>(
    core: &Core,
    record: &'a TaskRecord,
    ids: &[u64],
) -> ApiResult<Vec<&'a TaskPoint>> {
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
    let points = first.iter().map(|id| record.point(*id));
    points
        .map(|point| point.filter(|p| can_leave(core, p)))
        .collect::<Option<_>>()
        .ok_or_else(|| ApiError::conflict("stale_points", "the selected points have changed"))
}

/// Writes the points after the request of a run. Returns their first ids.
pub(super) fn append(
    core: &Core,
    record: &TaskRecord,
    ids: &[u64],
    text: &mut String,
) -> ApiResult<Vec<u64>> {
    let points = chosen(core, record, ids)?;
    write_after(text, &points_for_agent(&points));
    Ok(points.iter().map(|p| p.id).collect())
}

/// The new task of moved points has no request but them.
fn write_after(text: &mut String, points: &str) {
    if !text.trim().is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(points);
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
    let chosen = chosen(
        core,
        record,
        &with_promised(core, record, &body.points, PointPromise::Review),
    )?;
    // The step that corrects copies the pictures its feedback names: their links stay as they are.
    write_after(&mut feedback, &points_for_agent(&chosen));
    let points = chosen.iter().map(|p| p.id).collect();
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
/// for the others, so that nobody does them again. A point that waits for the human is not its
/// business any more, and one no agent read yet comes in its own message.
pub(super) fn restore(record: &TaskRecord, execution: &ExecutionId, text: &mut String) {
    let given = record.points.iter().filter(|p| {
        let last = p.rounds.last();
        last.is_some_and(|r| r.received_at.is_some() && r.execution.as_ref() == Some(execution))
            && p.opinion().is_none_or(|opinion| opinion.good)
    });
    let (handled, open): (Vec<&TaskPoint>, Vec<_>) =
        given.partition(|p| p.item.status.is_handled());
    if !handled.is_empty() {
        let ids: Vec<String> = handled.iter().map(|p| format!("#{}", p.id)).collect();
        write_after(
            text,
            &format!("Points already handled: {}.", ids.join(", ")),
        );
    }
    if !open.is_empty() {
        write_after(text, &points_for_agent(&open));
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
            place: None,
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
        let open: Vec<&TaskPoint> = record.points[1..3].iter().collect();
        assert_eq!(
            text,
            format!(
                "Request.\n\nPoints already handled: #2, #5.\n\n{}",
                points_for_agent(&open)
            )
        );

        // Nothing to say about points nobody handled, nor when none was sent.
        record.points.retain(|p| p.id == 4);
        let mut text = String::new();
        restore(&record, &"run".into(), &mut text);
        assert!(text.ends_with("\n\n### #4\n\nPrices") && !text.contains("handled"));
        let mut text = String::new();
        restore(&record, &"unknown".into(), &mut text);
        assert_eq!(text, "");
    }
}
