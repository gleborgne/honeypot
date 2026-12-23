//! The groups of projects (§8). Every answer that changes the tree gives the new one.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::{GroupId, ProjectId, ProjectTree, RemovedGroup};
use serde::{Deserialize, Serialize};

use super::{ApiJson, project_id};
use crate::AppState;
use crate::error::ApiResult;

/// `GET /groups`.
pub async fn tree(State(state): State<AppState>) -> Json<ProjectTree> {
    Json(state.core.tree())
}

#[derive(Deserialize)]
pub struct CreateGroup {
    name: String,
    #[serde(default)]
    parent: Option<GroupId>,
    /// Projects to put in it.
    #[serde(default)]
    projects: Vec<ProjectId>,
}

#[derive(Serialize)]
pub struct Created {
    id: GroupId,
}

/// `POST /groups`.
pub async fn create(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CreateGroup>,
) -> ApiResult<(StatusCode, Json<Created>)> {
    let id = state
        .core
        .create_group(&body.name, body.parent, body.projects)?;
    Ok((StatusCode::CREATED, Json(Created { id })))
}

#[derive(Deserialize)]
pub struct Rename {
    name: String,
}

/// `PATCH /groups/{g}`: a new name.
pub async fn rename(
    State(state): State<AppState>,
    Path(group): Path<GroupId>,
    ApiJson(body): ApiJson<Rename>,
) -> ApiResult<Json<ProjectTree>> {
    state.core.rename_group(&group, &body.name)?;
    Ok(Json(state.core.tree()))
}

/// Where something goes: a group, or the top of the tree (`null`).
#[derive(Deserialize)]
pub struct Place {
    group: Option<GroupId>,
}

/// `PUT /groups/{g}/place`.
pub async fn move_group(
    State(state): State<AppState>,
    Path(group): Path<GroupId>,
    ApiJson(body): ApiJson<Place>,
) -> ApiResult<Json<ProjectTree>> {
    state.core.move_group(&group, body.group)?;
    Ok(Json(state.core.tree()))
}

/// `PUT /projects/{p}/place`.
pub async fn place_project(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<Place>,
) -> ApiResult<Json<ProjectTree>> {
    state.core.place_project(&project_id(project), body.group)?;
    Ok(Json(state.core.tree()))
}

/// `DELETE /groups/{g}`: what it held goes up one level. The answer, sent to
/// `POST /groups/restore`, puts everything back.
pub async fn remove(
    State(state): State<AppState>,
    Path(group): Path<GroupId>,
) -> ApiResult<Json<RemovedGroup>> {
    Ok(Json(state.core.remove_group(&group)?))
}

/// `POST /groups/restore`.
pub async fn restore(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<RemovedGroup>,
) -> ApiResult<Json<ProjectTree>> {
    state.core.restore_group(&body)?;
    Ok(Json(state.core.tree()))
}
