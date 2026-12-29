//! The tasks that come back in a project (spec §8). The work is in [`crate::repeats`].

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use honeypot_core::repeat::{ProjectRepeats, RepeatDraft};
use honeypot_core::{ProjectId, TaskId};
use serde_json::{Value, json};

use super::executions::{StartBody, launch, resolve};
use super::{ApiJson, project_id};
use crate::core::Core;
use crate::error::ApiResult;
use crate::{AppState, repeats};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/projects/{project}/repeats", get(list).post(add))
        .route("/projects/{project}/repeats/{id}", put(edit).delete(remove))
        .route("/projects/{project}/repeats/{id}/pause", post(pause))
        .route("/projects/{project}/repeats/{id}/resume", post(resume))
        .route("/projects/{project}/repeats/{id}/start", post(start))
}

fn known(state: &AppState, project: String) -> ApiResult<ProjectId> {
    let project = project_id(project);
    state.core.project(&project)?;
    Ok(project)
}

async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ProjectRepeats>> {
    let project = known(&state, project)?;
    Ok(Json(repeats::list(&state.core, &project)?))
}

async fn add(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(draft): ApiJson<RepeatDraft>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let project = known(&state, project)?;
    let id = repeats::add(&state.core, &project, draft)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

async fn edit(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    ApiJson(draft): ApiJson<RepeatDraft>,
) -> ApiResult<StatusCode> {
    let project = known(&state, project)?;
    repeats::edit(&state.core, &project, &id, draft)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let project = known(&state, project)?;
    repeats::remove(&state.core, &project, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn pause(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let project = known(&state, project)?;
    repeats::pause(&state.core, &project, &id, true)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn resume(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let project = known(&state, project)?;
    repeats::pause(&state.core, &project, &id, false)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Starts it now; its next date stays.
async fn start(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let project = known(&state, project)?;
    let task = repeats::start(&state.core, &project, &id).await?;
    Ok(Json(json!({ "task": task })))
}

/// Refuses a recipe the project does not have.
pub(crate) fn resolve_launch(
    core: &Core,
    project: &ProjectId,
    orchestration: &str,
) -> ApiResult<()> {
    resolve(&core.catalog(), project, orchestration).map(|_| ())
}

/// Launches the task of a repetition, in its own copy of the code.
pub(crate) async fn launch_repeat(
    core: &Arc<Core>,
    project: &ProjectId,
    task: &TaskId,
    orchestration: &str,
) -> ApiResult<()> {
    let body = StartBody::new(
        orchestration.to_owned(),
        None,
        None,
        None,
        Vec::new(),
        Vec::new(),
        false,
    );
    launch(Arc::clone(core), project.clone(), task.clone(), body)
        .await
        .map(|_| ())
}
