//! Projects: the list of the root folder's projects, and which ones are added.

use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::ProjectId;
use serde::{Deserialize, Serialize};

use super::{ApiJson, project_id};
use crate::AppState;
use crate::error::ApiResult;

#[derive(Serialize)]
pub struct RepoView {
    name: String,
    path: String,
}

#[derive(Serialize)]
pub struct ProjectView {
    id: ProjectId,
    name: Option<String>,
    home_dir: Option<PathBuf>,
    /// Added to HoneyPot (journal open, tasks possible).
    added: bool,
    /// Present in the root folder. An added project that vanished from the root folder
    /// keeps its data but cannot start executions.
    in_catalog: bool,
    repos: Vec<RepoView>,
    tasks: Option<usize>,
}

pub async fn list(State(state): State<AppState>) -> ApiResult<Json<Vec<ProjectView>>> {
    let core = &state.core;
    let catalog = core.catalog();
    let added = core.global_state().projects;

    let mut ids: Vec<ProjectId> = catalog
        .projects
        .keys()
        .map(|k| ProjectId::from(k.as_str()))
        .collect();
    for id in added.keys() {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    ids.sort();

    let views = ids
        .into_iter()
        .map(|id| {
            let entry = catalog.projects.get(id.as_str());
            let record = added.get(&id);
            ProjectView {
                name: entry.map(|e| e.config.value.name.clone()),
                home_dir: entry
                    .map(|e| e.home_dir.clone())
                    .or_else(|| record.map(|r| r.home_dir.clone())),
                added: record.is_some(),
                in_catalog: entry.is_some(),
                repos: entry
                    .map(|e| {
                        e.config
                            .value
                            .repos
                            .iter()
                            .map(|r| RepoView {
                                name: r.name.clone(),
                                path: r.path.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                tasks: core.project_state(&id).ok().map(|s| s.tasks.len()),
                id,
            }
        })
        .collect();
    Ok(Json(views))
}

#[derive(Deserialize)]
pub struct AddProject {
    /// Name of the project's folder under `projets/` of the root folder.
    id: String,
}

pub async fn add(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<AddProject>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    let id = project_id(body.id);
    let created = state.core.add_project(&id)?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(serde_json::json!({ "id": id, "created": created })),
    ))
}

pub async fn remove(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<StatusCode> {
    state.core.remove_project(&project_id(project))?;
    Ok(StatusCode::NO_CONTENT)
}
