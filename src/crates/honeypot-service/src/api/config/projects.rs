//! Routes of the projects: configuration, prompt, repositories, learned permissions.

use crate::AppState;
use crate::api::{ApiJson, ApiQuery};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use honeypot_config::model::ProjectConfig;
use honeypot_config::writer::{RootWriter, WriteError, read_text};
use honeypot_core::ProjectId;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use super::{
    LangQuery, agent_file, blocking, check_project, locale, location_of, not_found, saved_json,
    touched, unknown_project, write_error,
};

/// Creates a project (`POST /projects` with a `config`), then adds it.
pub(crate) async fn create_project(
    state: &AppState,
    id: Option<String>,
    config: ProjectConfig,
    lang: Option<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(lang.as_deref());
    blocking(state, move |core| {
        let (id, saved) = core
            .write_root(|w| {
                // Under the lock of the writes: a free id stays free.
                let id = id.unwrap_or_else(|| w.free_project_key(&config.name));
                let saved = w.create_project(&id, &config)?;
                let t = touched("project", &id, Some(&id), &saved.path);
                Ok(((id, saved), t))
            })
            .map_err(|e| write_error(e, &locale))?;
        core.add_project(&ProjectId::from(id.as_str()))?;
        Ok((
            StatusCode::CREATED,
            Json(json!({ "id": id, "created": true, "path": saved.path, "hash": saved.hash })),
        ))
    })
    .await
}

pub async fn get_project(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let entry = catalog
            .projects
            .get(&project)
            .ok_or_else(|| unknown_project(&project))?;
        let path = entry.config.path.clone();
        let file = read_text(&path)
            .map_err(ApiError::internal)?
            .ok_or_else(|| not_found("project", &project))?;
        let prompt_path = RootWriter::new(&core.root, &catalog).prompt_file(&project);
        let prompt = read_text(&prompt_path).map_err(ApiError::internal)?;
        Ok(Json(json!({
            "id": project,
            "path": path,
            "hash": file.hash,
            "text": file.text,
            "config": entry.config.value,
            "prompt": {
                "path": prompt_path,
                "hash": prompt.as_ref().map(|p| p.hash.clone()),
                "text": prompt.map(|p| p.text).unwrap_or_default(),
            },
        })))
    })
    .await
}

#[derive(Deserialize)]
pub struct PutProject {
    hash: String,
    /// The structured content (targeted patch of the file)...
    #[serde(default)]
    config: Option<ProjectConfig>,
    /// ...or the YAML text as typed (comments kept). Exactly one of the two.
    #[serde(default)]
    text: Option<String>,
}

pub async fn put_project(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<PutProject>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        check_project(&core.catalog(), Some(&project))?;
        if body.config.is_some() == body.text.is_some() {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "send exactly one of `config` and `text`",
            ));
        }
        let saved = core
            .write_root(|w| {
                let saved = match (&body.config, &body.text) {
                    (Some(config), _) => w.update_project(&project, &body.hash, config)?,
                    (None, text) => w.update_project_text(
                        &project,
                        &body.hash,
                        text.as_deref().unwrap_or_default(),
                    )?,
                };
                let t = touched("project", &project, Some(&project), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

#[derive(Deserialize)]
pub struct PutPrompt {
    /// Hash of the `AGENTS.md` read, `null` when it did not exist.
    hash: Option<String>,
    text: String,
}

pub async fn put_prompt(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
    ApiJson(body): ApiJson<PutPrompt>,
) -> ApiResult<Json<Value>> {
    let locale = locale(None);
    blocking(&state, move |core| {
        check_project(&core.catalog(), Some(&project))?;
        let saved = core
            .write_root(|w| {
                let saved = w.write_prompt(&project, body.hash.as_deref(), &body.text)?;
                let t = touched("prompt", &project, Some(&project), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

/// Deletes `projects/<p>/` (`DELETE /projects/{p}?files=true`, after removing it).
pub(crate) fn delete_project_files(core: &Core, project: &str) -> ApiResult<()> {
    core.write_root(|w| {
        let dir = w.delete_project_files(project)?;
        let mut t = touched("project", project, Some(project), &dir);
        t.exists = false;
        Ok(((), t))
    })
    .map_err(|e| write_error(e, &locale(None)))
}

pub async fn repos_status(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let entry = catalog
            .projects
            .get(&project)
            .ok_or_else(|| unknown_project(&project))?;
        let repos: Vec<Value> = entry
            .config
            .value
            .repos
            .iter()
            .map(|repo| {
                let path = Path::new(&repo.path);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    entry.home_dir.join(path)
                };
                let exists = path.is_dir();
                let status = exists
                    .then(|| honeypot_git::Repo::open(&path).ok())
                    .flatten()
                    .and_then(|r| r.status_summary().ok());
                json!({
                    "name": repo.name,
                    "path": path,
                    "exists": exists,
                    "git": status.is_some(),
                    "branch": status.as_ref().and_then(|s| s.branch.clone()),
                    "dirty": status.as_ref().map(|s| s.dirty),
                    "ahead": status.as_ref().and_then(|s| s.ahead),
                    "behind": status.as_ref().and_then(|s| s.behind),
                })
            })
            .collect();
        Ok(Json(Value::Array(repos)))
    })
    .await
}

pub async fn learned_permissions(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    let catalog = state.core.catalog();
    let entry = catalog
        .projects
        .get(&project)
        .ok_or_else(|| unknown_project(&project))?;
    let agents: Vec<Value> = catalog
        .agents_for(Some(&project))
        .into_iter()
        .filter(|(_, f)| !f.value.learned_permissions.is_empty())
        .map(|(name, f)| {
            json!({
                "name": name,
                "project": location_of(&catalog, &f.path),
                "path": f.path,
                "rules": f.value.learned_permissions,
            })
        })
        .collect();
    Ok(Json(json!({
        "project": {
            "path": entry.config.path,
            "rules": entry.config.value.learned_permissions,
        },
        "agents": agents,
    })))
}

#[derive(Deserialize)]
pub struct RevokeQuery {
    /// Agent (seen from the project) whose rule to revoke; absent = the project's rule.
    agent: Option<String>,
    /// One pattern of a pattern list; absent = the whole category.
    pattern: Option<String>,
    lang: Option<String>,
}

pub async fn revoke_learned(
    State(state): State<AppState>,
    UrlPath((project, category)): UrlPath<(String, String)>,
    ApiQuery(q): ApiQuery<RevokeQuery>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        check_project(&core.catalog(), Some(&project))?;
        let pattern = q.pattern.as_deref();
        let saved = core
            .write_root(|w| match q.agent.as_deref() {
                None => {
                    let saved = w.revoke_for_project(&project, &category, pattern)?;
                    let t = touched("project", &project, Some(&project), &saved.path);
                    Ok((saved, t))
                }
                Some(agent) => {
                    let (location, path) = agent_file(w.catalog, Some(&project), agent)
                        .ok_or_else(|| WriteError::NotFound(PathBuf::from(agent)))?;
                    let saved =
                        w.revoke_for_agent(location.as_deref(), &path, &category, pattern)?;
                    let t = touched("agent", agent, location.as_deref(), &saved.path);
                    Ok((saved, t))
                }
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}
