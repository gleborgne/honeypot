//! What the human prepares alone: the points they keep for themselves, and the review they are
//! writing, the same on each of their devices.
//!
//! Only these routes read them. Like the private notes, they are not in the journal of the task:
//! no prompt, no tool, no concierge and no search of the agents can get them.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use honeypot_core::private_draft::{MAX_DRAFT_CHARS, MAX_PRIVATE_POINTS};
use honeypot_core::projection::PointView;
use honeypot_core::{PointPlace, PrivatePoint, ReviewDraft, TaskId};
use honeypot_store::DraftWrite;
use serde::Deserialize;

use super::points;
use super::private_notes::check_open;
use super::{ApiJson, ApiQuery, task_id};
use crate::AppState;
use crate::core::{Core, Frame, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/private-points", get(list).post(add))
        .route(
            "/tasks/{task}/private-points/{point}",
            put(edit).delete(remove),
        )
        .route("/tasks/{task}/private-points/{point}/share", post(share))
        .route(
            "/tasks/{task}/review-draft",
            get(draft).put(write_draft).delete(empty_draft),
        )
}

// ---------------------------------------------------------------------------
// Points for me
// ---------------------------------------------------------------------------

/// `GET /tasks/{t}/private-points`, oldest first.
async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<PrivatePoint>>> {
    let runtime = state.core.task(&task_id(task))?;
    let _guard = lock(&runtime.documents);
    read(&runtime).map(Json)
}

fn read(runtime: &TaskRuntime) -> ApiResult<Vec<PrivatePoint>> {
    honeypot_store::private_points(&runtime.folder).map_err(ApiError::internal)
}

/// Changes the points in one go, then tells the screens.
fn change<T>(
    core: &Core,
    task: &TaskId,
    f: impl FnOnce(&mut Vec<PrivatePoint>) -> ApiResult<T>,
) -> ApiResult<T> {
    let runtime = core.task(task)?;
    let done = {
        let _guard = lock(&runtime.documents);
        check_open(&runtime, task)?;
        let mut points = read(&runtime)?;
        let done = f(&mut points)?;
        honeypot_store::write_private_points(&runtime.folder, &points)
            .map_err(ApiError::internal)?;
        done
    };
    core.publish(Frame::PrivateDraftsChanged { task: task.clone() });
    Ok(done)
}

fn position(points: &[PrivatePoint], id: &str) -> ApiResult<usize> {
    let at = points.iter().position(|p| p.id == id);
    at.ok_or_else(|| {
        ApiError::not_found(
            "unknown_private_point",
            format!("no private point {id} in this task"),
        )
    })
}

#[derive(Deserialize)]
struct Written {
    text: String,
    #[serde(default)]
    place: Option<PointPlace>,
}

impl Written {
    fn checked(self) -> ApiResult<(String, Option<Box<PointPlace>>)> {
        if self.text.trim().is_empty() {
            return Err(ApiError::invalid(
                "empty_point",
                "a point needs text or an image",
            ));
        }
        if self.text.chars().count() > MAX_DRAFT_CHARS {
            return Err(too_long());
        }
        Ok((self.text, points::placed(self.place)?))
    }
}

fn too_long() -> ApiError {
    ApiError::invalid(
        "draft_too_long",
        format!("a text has {MAX_DRAFT_CHARS} characters at most"),
    )
}

/// `POST /tasks/{t}/private-points`.
async fn add(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<Written>,
) -> ApiResult<(StatusCode, Json<PrivatePoint>)> {
    let core = &state.core;
    let (text, place) = body.checked()?;
    let point = PrivatePoint {
        id: uuid::Uuid::now_v7().simple().to_string(),
        at: core.now(),
        text,
        place,
    };
    let added = change(core, &task_id(task), |points| {
        if points.len() >= MAX_PRIVATE_POINTS {
            return Err(ApiError::conflict(
                "too_many_points",
                format!("{MAX_PRIVATE_POINTS} private points at most: remove some first"),
            ));
        }
        points.push(point.clone());
        Ok(point)
    })?;
    Ok((StatusCode::CREATED, Json(added)))
}

/// `PUT /tasks/{t}/private-points/{id}`. Without a place, it keeps the one it has.
async fn edit(
    State(state): State<AppState>,
    Path((task, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<Written>,
) -> ApiResult<Json<PrivatePoint>> {
    let (text, place) = body.checked()?;
    let task = task_id(task);
    // Not while it is being shared: the point of the task would keep the old words.
    let runtime = state.core.task(&task)?;
    let _gate = runtime.gate.lock().await;
    let edited = change(&state.core, &task, |points| {
        let index = position(points, &id)?;
        let point = &mut points[index];
        point.text = text;
        if place.is_some() {
            point.place = place;
        }
        Ok(point.clone())
    });
    edited.map(Json)
}

/// `DELETE /tasks/{t}/private-points/{id}`.
async fn remove(
    State(state): State<AppState>,
    Path((task, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let task = task_id(task);
    // The same as for a change: what was deleted is not shared at the same time.
    let runtime = state.core.task(&task)?;
    let _gate = runtime.gate.lock().await;
    change(&state.core, &task, |points| {
        let index = position(points, &id)?;
        points.remove(index);
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
struct ShareBody {
    /// It leaves with the next review rather than with a launch.
    #[serde(default)]
    review: bool,
}

/// `POST /tasks/{t}/private-points/{id}/share`: a point of the task from now on, with a number.
/// No agent starts.
async fn share(
    State(state): State<AppState>,
    Path((task, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<ShareBody>,
) -> ApiResult<(StatusCode, Json<PointView>)> {
    let core = &state.core;
    let task = task_id(task);
    let runtime = core.task(&task)?;
    // Two devices that share it at once make one point.
    let _gate = runtime.gate.lock().await;
    let point = {
        let _guard = lock(&runtime.documents);
        let points = read(&runtime)?;
        points[position(&points, &id)?].clone()
    };
    let place = point.place.map(|place| *place);
    let added = points::add_one(core, &task, point.text, body.review, place, None)?;
    // In that order: a stop in between shows it twice, and loses nothing.
    change(core, &task, |points| {
        points.retain(|p| p.id != id);
        Ok(())
    })?;
    let view = points::view(core, &task, added)?;
    Ok((StatusCode::CREATED, Json(view)))
}

// ---------------------------------------------------------------------------
// The review being written
// ---------------------------------------------------------------------------

/// `GET /tasks/{t}/review-draft`. Empty when nothing is written.
async fn draft(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<ReviewDraft>> {
    let runtime = state.core.task(&task_id(task))?;
    let _guard = lock(&runtime.documents);
    let draft = honeypot_store::review_draft(&runtime.folder).map_err(ApiError::internal)?;
    Ok(Json(draft))
}

/// `PUT /tasks/{t}/review-draft`, with the revision it was read at.
async fn write_draft(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<ReviewDraft>,
) -> ApiResult<Json<ReviewDraft>> {
    if !body.fits() {
        return Err(too_long());
    }
    write(&state.core, &task_id(task), body).map(Json)
}

#[derive(Deserialize)]
struct RevisionQuery {
    revision: u64,
}

/// `DELETE /tasks/{t}/review-draft?revision=`: the review was sent, or given up.
async fn empty_draft(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<RevisionQuery>,
) -> ApiResult<Json<ReviewDraft>> {
    let empty = ReviewDraft {
        revision: query.revision,
        ..ReviewDraft::default()
    };
    write(&state.core, &task_id(task), empty).map(Json)
}

/// The review the human answers with is the draft at `revision`: refused when another device wrote
/// in it since.
pub(super) fn check_draft(core: &Core, task: &TaskId, revision: u64) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let _guard = lock(&runtime.documents);
    let kept = honeypot_store::review_draft(&runtime.folder).map_err(ApiError::internal)?;
    match kept.revision == revision {
        true => Ok(()),
        false => Err(changed(&kept)?),
    }
}

/// The answer left: its draft goes, unless somebody wrote in it meanwhile.
pub(super) fn sent_draft(core: &Core, task: &TaskId, revision: u64) {
    let empty = ReviewDraft {
        revision,
        ..ReviewDraft::default()
    };
    if let Err(e) = write(core, task, empty) {
        tracing::warn!(task = %task, error = %e, "the draft of a review that was sent stays");
    }
}

fn changed(kept: &ReviewDraft) -> ApiResult<ApiError> {
    let kept = serde_json::to_value(kept).map_err(ApiError::internal)?;
    let text = "another device wrote the review since: read it again";
    Ok(ApiError::conflict("draft_changed", text).with("draft", kept))
}

fn write(core: &Core, task: &TaskId, draft: ReviewDraft) -> ApiResult<ReviewDraft> {
    let runtime = core.task(task)?;
    let draft = ReviewDraft {
        at: Some(core.now()),
        ..draft
    };
    let written = {
        let _guard = lock(&runtime.documents);
        check_open(&runtime, task)?;
        honeypot_store::write_review_draft(&runtime.folder, draft).map_err(ApiError::internal)?
    };
    match written {
        DraftWrite::Written(draft) => {
            core.publish(Frame::PrivateDraftsChanged { task: task.clone() });
            Ok(draft)
        }
        DraftWrite::Stale(kept) => Err(changed(&kept)?),
    }
}
