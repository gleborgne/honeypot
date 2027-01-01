//! What the human has not seen yet (`honeypot_core::visit`): one mark for the app and the phones.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_core::Visit;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ApiJson, task_id};
use crate::AppState;
use crate::core::{Core, Frame, lock};
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/visit", get(read).put(put_mark))
        .route("/visit/present", post(present))
        .route("/visit/seen", post(seen))
        .route("/tasks/{task}/summary-seen", post(summary_seen))
        .route("/tasks/{task}/opened", post(opened))
}

/// The apps are told when what is new changes, not at each sign of presence.
pub(super) fn change(core: &Core, change: impl FnOnce(&mut Visit)) -> ApiResult<Visit> {
    let (before, now) = {
        let mut store = lock(&core.visit);
        let before = store.visit().clone();
        let now = store.change(change).map_err(ApiError::internal)?.clone();
        (before, now)
    };
    let read = before.read != now.read || before.summaries != now.summaries;
    if read || before.mark != now.mark || before.opened != now.opened {
        let mark = now.mark;
        core.publish(Frame::VisitChanged { mark, read });
    }
    Ok(now)
}

/// `GET /visit`.
async fn read(State(state): State<AppState>) -> Json<Visit> {
    Json(lock(&state.core.visit).visit().clone())
}

/// `POST /visit/present`: an app or a phone is in view.
async fn present(State(state): State<AppState>) -> ApiResult<Json<Visit>> {
    let now = state.core.now();
    Ok(Json(change(&state.core, |visit| visit.present(now))?))
}

#[derive(Serialize)]
struct Seen {
    #[serde(flatten)]
    visit: Visit,
    /// The mark before: `PUT /visit` takes it back.
    old_mark: Timestamp,
}

/// `POST /visit/seen`: the human saw everything.
async fn seen(State(state): State<AppState>) -> ApiResult<Json<Seen>> {
    let now = state.core.now();
    let mut old_mark = now;
    let visit = change(&state.core, |visit| {
        old_mark = visit.mark;
        visit.mark = now.max(visit.mark);
    })?;
    Ok(Json(Seen { visit, old_mark }))
}

#[derive(Deserialize)]
struct Mark {
    mark: Timestamp,
}

/// `PUT /visit`: back to an older mark.
async fn put_mark(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<Mark>,
) -> ApiResult<Json<Visit>> {
    // A mark ahead of now would hide what comes next.
    let mark = body.mark.min(state.core.now());
    Ok(Json(change(&state.core, |visit| visit.mark = mark)?))
}

async fn summary_seen(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<Mark>,
) -> ApiResult<StatusCode> {
    let task = task_id(task);
    state.core.task(&task)?;
    let through = body.mark.min(state.core.now());
    change(&state.core, |visit| visit.summary_seen(task, through))?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /tasks/{t}/opened`: the human looks at the task.
async fn opened(State(state): State<AppState>, Path(task): Path<String>) -> ApiResult<StatusCode> {
    let task = task_id(task);
    state.core.task(&task)?;
    let now = state.core.now();
    change(&state.core, |visit| {
        visit.opened.insert(task, now);
    })?;
    Ok(StatusCode::NO_CONTENT)
}
