//! The logbook of a task, and the small texts the concierge writes when asked.

use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use honeypot_core::batch::{BatchId, BatchNote};
use honeypot_core::projection::{BatchEntry, Standing};
use honeypot_core::{Actor, BatchNoted, TaskEvent, TaskId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::{ApiJson, task_id};
use crate::AppState;
use crate::batches::unknown_batch;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use crate::task_concierge::jobs::{self, note, pull_request, since, split, versions};

/// Most lines the human may write in one part of a note, and the longest one.
const MAX_LINES: usize = 20;
const MAX_LINE: usize = 500;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/logbook", get(read))
        .route("/tasks/{task}/logbook/{batch}", put(edit))
        .route("/tasks/{task}/logbook/{batch}/redo", post(redo))
        .route("/concierge/since", post(what_happened))
        .route("/tasks/{task}/documents/{name}/explain", post(explain))
        .route("/tasks/{task}/points/split", post(split_points))
        .route("/tasks/{task}/pull-request-text", post(pull_request_text))
}

#[derive(Serialize)]
struct Logbook {
    /// Latest last.
    entries: Vec<BatchEntry>,
    /// Older ones, not given.
    more: u32,
    standing: Option<Standing>,
    /// The batches whose note is being written.
    writing: Vec<BatchId>,
    /// Why the concierge writes no note now.
    note_unavailable: Option<&'static str>,
}

/// `GET /tasks/{t}/logbook`.
async fn read(State(state): State<AppState>, Path(task): Path<String>) -> ApiResult<Json<Logbook>> {
    let core = &state.core;
    let task = task_id(task);
    let (entries, more, standing) = core.task(&task)?.read(|state| {
        (
            state.logbook.clone(),
            state.logbook_more,
            state.standing.clone(),
        )
    });
    Ok(Json(Logbook {
        writing: core.batches.noting(&entries),
        entries,
        more,
        standing,
        note_unavailable: jobs::reason_now(core, Some(&task)).map(|why| why.code()),
    }))
}

fn entry(core: &Core, task: &TaskId, batch: &BatchId) -> ApiResult<BatchEntry> {
    let found = core.task(task)?.read(|state| state.batch(batch).cloned());
    found.ok_or_else(|| unknown_batch(batch))
}

#[derive(Deserialize)]
struct NoteBody {
    done: Vec<String>,
    #[serde(default)]
    left: Vec<String>,
    #[serde(default)]
    decide: Vec<String>,
    #[serde(default)]
    now: Option<String>,
}

fn clean(lines: Vec<String>) -> ApiResult<Vec<String>> {
    let lines = lines.into_iter().map(|line| line.trim().to_owned());
    let lines: Vec<String> = lines.filter(|line| !line.is_empty()).collect();
    if lines.len() > MAX_LINES || lines.iter().any(|l| l.chars().count() > MAX_LINE) {
        return Err(ApiError::invalid(
            "invalid",
            format!("at most {MAX_LINES} lines of {MAX_LINE} characters"),
        ));
    }
    Ok(lines)
}

/// `PUT /tasks/{t}/logbook/{b}`: the human writes the note.
async fn edit(
    State(state): State<AppState>,
    Path((task, batch)): Path<(String, String)>,
    ApiJson(body): ApiJson<NoteBody>,
) -> ApiResult<Json<BatchEntry>> {
    let (task, batch) = (task_id(task), BatchId::from(batch));
    let note = BatchNote {
        focus: None,
        done: clean(body.done)?,
        left: clean(body.left)?,
        decide: clean(body.decide)?,
        now: clean(body.now.into_iter().collect())?.pop(),
    };
    let core = Arc::clone(&state.core);
    let written = tokio::task::spawn_blocking(move || {
        let _one_writer = core.batches.write();
        entry(&core, &task, &batch)?;
        let noted = BatchNoted {
            batch: batch.clone(),
            note,
            by: Actor::Human,
        };
        core.append_task(&task, TaskEvent::BatchNoted(noted))?;
        entry(&core, &task, &batch)
    });
    Ok(Json(written.await.map_err(ApiError::internal)??))
}

#[derive(Deserialize)]
struct Redo {
    #[serde(default)]
    force: bool,
}

/// `POST /tasks/{t}/logbook/{b}/redo`: the concierge writes the note again.
async fn redo(
    State(state): State<AppState>,
    Path((task, batch)): Path<(String, String)>,
    ApiJson(body): ApiJson<Redo>,
) -> ApiResult<Json<BatchEntry>> {
    let (task, batch) = (task_id(task), BatchId::from(batch));
    let now = entry(&state.core, &task, &batch)?;
    if !body.force && now.note.is_some_and(|n| n.by == Actor::Human) {
        return Err(note::edited_by_human());
    }
    // On its own: a client that leaves does not cut a session half way.
    let core = Arc::clone(&state.core);
    let work = tokio::spawn(async move {
        let by_hand = match body.force {
            true => note::ByHand::Replaced,
            false => note::ByHand::Kept,
        };
        note::write(&core, &task, &batch, by_hand, false).await?;
        entry(&core, &task, &batch)
    });
    Ok(Json(work.await.map_err(ApiError::internal)??))
}

#[derive(Deserialize)]
struct SinceBody {
    #[serde(default)]
    since: Option<Timestamp>,
}

/// `POST /concierge/since`: what happened since the last visit, or since a moment.
async fn what_happened(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<SinceBody>,
) -> ApiResult<Json<since::Since>> {
    Ok(Json(since::write(&state.core, body.since).await?))
}

#[derive(Deserialize)]
struct Versions {
    from: u32,
    to: u32,
}

#[derive(Serialize)]
struct Explained {
    /// `null`: both versions say the same.
    text: Option<String>,
}

/// `POST /tasks/{t}/documents/{d}/explain`.
async fn explain(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<Versions>,
) -> ApiResult<Json<Explained>> {
    let versions = (body.from, body.to);
    let text = versions::write(&state.core, &task_id(task), name, versions).await?;
    Ok(Json(Explained { text }))
}

#[derive(Deserialize)]
struct SplitBody {
    text: String,
}

/// `POST /tasks/{t}/points/split`: creates nothing.
async fn split_points(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<SplitBody>,
) -> ApiResult<Json<split::Split>> {
    Ok(Json(
        split::write(&state.core, &task_id(task), body.text).await?,
    ))
}

/// `POST /tasks/{t}/pull-request-text`.
async fn pull_request_text(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(wanted): ApiJson<pull_request::Wanted>,
) -> ApiResult<Json<pull_request::PullRequestText>> {
    Ok(Json(
        pull_request::write(&state.core, &task_id(task), wanted).await?,
    ))
}
