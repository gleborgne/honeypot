//! What the human says about one point, or about their order: change it, take it back, drop it,
//! judge its answer, let it leave later.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::{
    PointAnswer, PointOpinion, PointState, PointView, TaskPoint, TaskRecord,
};
use honeypot_core::{
    ItemStatus, PointChange, PointChanged, PointPlace, PointPromise, PointsOrdered, TaskEvent,
    TaskId,
};
use serde::Deserialize;

use super::carried::{promise, rewrite};
use super::marks::Seen;
use super::{can_leave, locked, marks, placed, state_of, view};
use crate::AppState;
use crate::api::ApiJson;
use crate::api::review::issued::knows_revision;
use crate::api::tasks::TaskPath;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// `…/points/{point}`: the task, and one of the ids of the point.
#[derive(Deserialize)]
pub struct PointPath {
    #[serde(flatten)]
    task: TaskPath,
    point: String,
}

impl PointPath {
    fn split(self) -> ApiResult<(TaskPath, u64)> {
        let id = (self.point.parse()).map_err(|_| unknown_point(&self.point))?;
        Ok((self.task, id))
    }
}

fn unknown_point(id: impl std::fmt::Display) -> ApiError {
    ApiError::not_found("unknown_point", format!("no point {id} in this task"))
}

fn received(id: u64) -> ApiError {
    ApiError::conflict(
        "point_received",
        format!("an agent already read the point {id}"),
    )
}

pub(in crate::api) fn stale() -> ApiError {
    ApiError::conflict("stale_points", "the selected points have changed")
}

fn find(record: &TaskRecord, id: u64) -> ApiResult<&TaskPoint> {
    record.point(id).ok_or_else(|| unknown_point(id))
}

fn append(core: &Core, task: &TaskId, id: u64, change: PointChange) -> ApiResult<()> {
    core.append_task(task, TaskEvent::PointChanged(PointChanged { id, change }))?;
    Ok(())
}

#[derive(Deserialize)]
pub struct EditPoint {
    text: String,
    /// Absent: as before.
    #[serde(default)]
    review: Option<bool>,
    #[serde(default)]
    place: Option<PointPlace>,
}

/// `PATCH …/points/{id}`, until an agent has read it.
pub async fn patch(
    State(state): State<AppState>,
    Path(path): Path<PointPath>,
    ApiJson(body): ApiJson<EditPoint>,
) -> ApiResult<Json<PointView>> {
    let (path, id) = path.split()?;
    let edited = locked(&state, path, move |core, task, record| {
        edit(core, task, record, id, body.text, body.review, body.place)?;
        view(core, task, id)
    });
    edited.await.map(Json)
}

pub(super) fn edit(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    id: u64,
    text: String,
    review: Option<bool>,
    place: Option<PointPlace>,
) -> ApiResult<u64> {
    if record.is_closed() {
        return Err(ApiError::conflict("task_closed", "reopen the task first"));
    }
    if text.trim().is_empty() {
        return Err(ApiError::invalid(
            "empty_point",
            "a point needs text or an image",
        ));
    }
    let point = find(record, id)?;
    if point.was_received() {
        return Err(received(id));
    }
    if !matches!(
        state_of(core, point),
        PointState::Available | PointState::Sent
    ) {
        return Err(stale());
    }
    let place = placed(place)?;
    let new = TaskPoint {
        text: text.clone(),
        place: place.as_deref().cloned().or(point.place.clone()),
        ..point.clone()
    };
    // The title the agent reads in the list follows the text.
    let new = retitled(new);
    if !rewrite(core, task, record, point, Some(&new))? {
        return Err(received(id));
    }
    let edited = TaskEvent::PointAdded {
        text,
        review: review.unwrap_or(point.review),
        replaces: Some(point.id),
        place,
        came_from: None,
        remark: None,
    };
    core.append_task(task, edited)?;
    Ok(point.id)
}

fn retitled(point: TaskPoint) -> TaskPoint {
    let mut point = point;
    let title = TaskPoint::new(point.id, point.created_at, &point.text, point.review);
    point.item.title = title.item.title;
    point
}

/// `DELETE …/points/{id}`: as if it was never asked, until an agent has read it.
pub async fn delete(
    State(state): State<AppState>,
    Path(path): Path<PointPath>,
) -> ApiResult<StatusCode> {
    let (path, id) = path.split()?;
    let done = locked(&state, path, move |core, task, record| {
        withdraw(core, task, record, id)
    });
    done.await.map(|()| StatusCode::NO_CONTENT)
}

/// The caller holds the gate of the task, and settled what was on its way.
pub(in crate::api) fn withdraw(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    id: u64,
) -> ApiResult<()> {
    let point = find(record, id)?;
    if point.was_received() {
        return Err(received(id));
    }
    if !matches!(
        state_of(core, point),
        PointState::Available | PointState::Sent
    ) {
        return Err(stale());
    }
    if !rewrite(core, task, record, point, None)? {
        return Err(received(id));
    }
    append(core, task, point.id, PointChange::Withdrawn)
}

/// `POST …/points/{id}/take-back`: a point that was sent waits for the human again.
pub async fn take_back(
    State(state): State<AppState>,
    Path(path): Path<PointPath>,
) -> ApiResult<StatusCode> {
    let (path, id) = path.split()?;
    let done = locked(&state, path, move |core, task, record| {
        let point = find(record, id)?;
        match state_of(core, point) {
            PointState::Available => Ok(()),
            PointState::Sent if rewrite(core, task, record, point, None)? => Ok(()),
            _ => Err(received(id)),
        }
    });
    done.await.map(|()| StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct DropBody {
    #[serde(default)]
    reason: Option<String>,
}

/// `POST …/points/{id}/drop`.
pub async fn drop_one(
    State(state): State<AppState>,
    Path(path): Path<PointPath>,
    ApiJson(body): ApiJson<DropBody>,
) -> ApiResult<StatusCode> {
    let (path, id) = path.split()?;
    let done = locked(&state, path, move |core, task, record| {
        let point = find(record, id)?;
        if state_of(core, point) == PointState::Dropped {
            return Ok(());
        }
        let point = &stopped(core, task, record, point)?;
        let reason = body.reason.map(|r| r.trim().to_owned());
        let reason = reason.filter(|r| !r.is_empty());
        append(core, task, point.id, PointChange::Dropped { reason })?;
        marks::moved(core, task, &point.item.id, ItemStatus::Dropped);
        Ok(())
    });
    done.await.map(|()| StatusCode::NO_CONTENT)
}

/// Nobody works on the point any more: it leaves the message that carries it, or the agent that
/// has it hears that it can stop. The point as it is then; a good one is refused.
pub(in crate::api) fn stopped(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    point: &TaskPoint,
) -> ApiResult<TaskPoint> {
    if state_of(core, point).is_closed() {
        return Err(stale());
    }
    rewrite(core, task, record, point, None)?;
    let board = core.board();
    let now = board
        .tasks
        .get(task)
        .and_then(|record| record.point(point.id));
    let now = now.ok_or_else(|| unknown_point(point.id))?.clone();
    if state_of(core, &now) == PointState::Doing {
        let text = format!(
            "The human dropped the point `task-points#{}`: do not work on it any more.",
            now.id
        );
        tell(core, &now, text);
    }
    Ok(now)
}

/// Tells the agent that has the point. It is only a courtesy: the document says it too.
fn tell(core: &Core, point: &TaskPoint, text: String) {
    let Some(round) = point.open_round() else {
        return;
    };
    let named = round.execution.as_ref().zip(round.agent.as_ref());
    let to = (round.worker.as_ref())
        .map(|w| (&w.execution, &w.agent))
        .or(named);
    if let Some((run, agent)) = to
        && let Err(e) = core.engine.send_concierge_message(run, agent, text)
    {
        tracing::debug!(agent = %agent, error = %e, "nobody to tell about a point");
    }
}

/// `POST …/points/{id}/restore`: undoes the last deletion, drop or opinion.
pub async fn restore(
    State(state): State<AppState>,
    Path(path): Path<PointPath>,
) -> ApiResult<Json<PointView>> {
    let (path, id) = path.split()?;
    let restored = locked(&state, path, move |core, task, record| {
        let nothing = || ApiError::conflict("nothing_to_restore", "nothing to undo on this point");
        let dropped = match record.point(id) {
            None if record.withdrawn.iter().any(|w| w.point.is(id)) => false,
            None => return Err(unknown_point(id)),
            Some(point) if point.moved_to.is_some() => return Err(nothing()),
            Some(point) => match state_of(core, point) {
                PointState::Dropped => true,
                _ if point.opinion().is_some() => false,
                _ => return Err(nothing()),
            },
        };
        append(core, task, id, PointChange::Restored)?;
        let view = view(core, task, id)?;
        if dropped && view.state == PointState::Doing {
            let text = format!(
                "The human wants the point `task-points#{}` after all:\n\n{}",
                view.point.id,
                view.point.for_agent()
            );
            tell(core, &view.point, text);
        }
        Ok(view)
    });
    restored.await.map(Json)
}

#[derive(Deserialize)]
pub struct JudgeBody {
    good: bool,
    #[serde(default)]
    note: Option<String>,
    /// The version of the work the human had before them.
    #[serde(default)]
    seen: Option<String>,
}

/// `POST …/points/{id}/judge`: good, or to do again. No agent starts.
pub async fn judge(
    State(state): State<AppState>,
    Path(path): Path<PointPath>,
    ApiJson(body): ApiJson<JudgeBody>,
) -> ApiResult<Json<PointView>> {
    let (path, id) = path.split()?;
    let JudgeBody { good, note, seen } = body;
    let looked = locked(&state, path.clone(), move |core, task, record| {
        let point = answered(core, record, id)?;
        let seen = match good {
            true => marks::seen(core, task, record, point, seen),
            false => Seen::Known(seen.filter(|seen| knows_revision(core, task, seen))),
        };
        Ok((Judged::of(point), seen))
    });
    let (round, seen) = looked.await?;
    let seen = match seen {
        Seen::Known(seen) => seen,
        Seen::Read(code) => tokio::task::spawn_blocking(move || code.read())
            .await
            .map_err(ApiError::internal)?,
    };
    let judged = locked(&state, path, move |core, task, record| {
        let point = answered(core, record, id)?;
        // Sent again, answered again or judged again while Git read the code.
        if Judged::of(point) != round {
            return Err(stale());
        }
        let note = note.filter(|n| !n.trim().is_empty());
        let change = PointChange::Judged { good, note, seen };
        append(core, task, point.id, change)?;
        view(core, task, id)
    });
    judged.await.map(Json)
}

/// A point with an answer, or that the human judged before.
fn answered<'a>(core: &Core, record: &'a TaskRecord, id: u64) -> ApiResult<&'a TaskPoint> {
    let point = find(record, id)?;
    let state = state_of(core, point);
    if state == PointState::ToCheck || (point.opinion().is_some() && state != PointState::Dropped) {
        return Ok(point);
    }
    Err(ApiError::conflict(
        "nothing_to_judge",
        "no agent answered this point yet",
    ))
}

/// What the human judges: how many times the point went out, its last answer, and what was
/// decided about it since.
#[derive(PartialEq)]
pub(in crate::api) struct Judged {
    rounds: usize,
    answer: Option<PointAnswer>,
    opinion: Option<PointOpinion>,
    status: ItemStatus,
    moved_to: Option<TaskId>,
}

impl Judged {
    pub fn of(point: &TaskPoint) -> Self {
        Self {
            rounds: point.rounds.len(),
            answer: point.rounds.last().and_then(|round| round.answer.clone()),
            opinion: point.opinion().cloned(),
            status: point.item.status,
            moved_to: point.moved_to.clone(),
        }
    }
}

/// `ids` with the first id of each point: known, and once each.
fn known(record: &TaskRecord, ids: &[u64]) -> ApiResult<Vec<u64>> {
    for id in ids {
        find(record, *id)?;
    }
    let first = record.point_ids(ids);
    match first.len() == ids.len() && !ids.is_empty() {
        true => Ok(first),
        false => Err(ApiError::invalid("invalid_points", "duplicate point")),
    }
}

#[derive(Deserialize)]
pub struct OrderBody {
    ids: Vec<u64>,
}

/// `PUT …/points/order`. The points left out keep their order, after these.
pub async fn order(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<OrderBody>,
) -> ApiResult<StatusCode> {
    let done = locked(&state, path, move |core, task, record| {
        let ids = known(record, &body.ids)?;
        core.append_task(task, TaskEvent::PointsOrdered(PointsOrdered { ids }))?;
        Ok(())
    });
    done.await.map(|()| StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct PromiseBody {
    ids: Vec<u64>,
    /// `null`: they wait for the human again.
    #[serde(default)]
    to: Option<PointPromise>,
}

/// `PUT …/points/promise`.
pub async fn promise_all(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<PromiseBody>,
) -> ApiResult<StatusCode> {
    let done = locked(&state, path, move |core, task, record| {
        let ids = known(record, &body.ids)?;
        if body.to.is_some() {
            if record.is_closed() {
                return Err(ApiError::conflict("task_closed", "reopen the task first"));
            }
            let mut points = ids.iter().filter_map(|id| record.point(*id));
            if !points.all(|p| can_leave(core, p)) {
                return Err(stale());
            }
        }
        promise(core, task, ids, body.to)
    });
    done.await.map(|()| StatusCode::NO_CONTENT)
}
