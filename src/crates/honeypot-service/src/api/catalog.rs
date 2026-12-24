//! The catalog read from the root folder: agents, orchestrations, diagnostics.

use axum::Json;
use axum::extract::State;
use honeypot_config::Severity;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ApiQuery;
use crate::AppState;
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct ScopeQuery {
    /// Project (folder name): shows the agents / orchestrations visible from it.
    project: Option<String>,
}

#[derive(Serialize)]
pub struct Entry {
    name: String,
    /// `root` or `project` (a project definition replaces the root one of the same name).
    scope: &'static str,
    path: std::path::PathBuf,
    definition: Value,
}

pub(super) fn check_project(
    catalog: &honeypot_config::Catalog,
    project: Option<&str>,
) -> ApiResult<()> {
    match project {
        Some(p) if !catalog.projects.contains_key(p) => Err(ApiError::not_found(
            "unknown_project",
            format!("no project {p} in the root folder"),
        )),
        _ => Ok(()),
    }
}

pub async fn agents(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<ScopeQuery>,
) -> ApiResult<Json<Vec<Entry>>> {
    let catalog = state.core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let local = q.project.as_deref().and_then(|p| catalog.projects.get(p));
    let entries = catalog
        .agents_for(q.project.as_deref())
        .into_iter()
        .map(|(name, file)| Entry {
            name: name.to_owned(),
            scope: if local.is_some_and(|p| p.agents.contains_key(name)) {
                "project"
            } else {
                "root"
            },
            path: file.path.clone(),
            definition: serde_json::to_value(&file.value).unwrap_or(Value::Null),
        })
        .collect();
    Ok(Json(entries))
}

pub async fn orchestrations(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<ScopeQuery>,
) -> ApiResult<Json<Vec<Entry>>> {
    let catalog = state.core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let local = q.project.as_deref().and_then(|p| catalog.projects.get(p));
    let entries = catalog
        .orchestrations_for(q.project.as_deref())
        .into_iter()
        .map(|(name, file)| Entry {
            name: name.to_owned(),
            scope: if local.is_some_and(|p| p.orchestrations.contains_key(name)) {
                "project"
            } else {
                "root"
            },
            path: file.path.clone(),
            definition: serde_json::to_value(&file.value).unwrap_or(Value::Null),
        })
        .collect();
    Ok(Json(entries))
}

#[derive(Deserialize)]
pub struct LangQuery {
    /// `en` or `fr`: language of the rendered `message` (default: `en`).
    lang: Option<String>,
}

pub async fn diagnostics(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
) -> Json<Value> {
    let locale = q
        .lang
        .as_deref()
        .and_then(honeypot_i18n::normalize_locale)
        .unwrap_or_else(|| honeypot_i18n::DEFAULT_LOCALE.to_owned());
    let catalog = state.core.catalog();
    let items: Vec<Value> = catalog
        .diagnostics
        .iter()
        .map(|d| {
            let args: serde_json::Map<String, Value> = d
                .args
                .iter()
                .map(|(k, v)| ((*k).to_owned(), Value::String(v.clone())))
                .collect();
            json!({
                "severity": match d.severity { Severity::Error => "error", Severity::Warning => "warning" },
                "path": d.path,
                "key": d.key,
                "args": args,
                "message": d.message_in(&locale),
            })
        })
        .collect();
    Json(json!({ "has_errors": catalog.has_errors(), "diagnostics": items }))
}

/// Forces a reload (the root folder is also watched).
pub async fn reload(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let core = std::sync::Arc::clone(&state.core);
    let catalog = tokio::task::spawn_blocking(move || core.reload_catalog())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "agents": catalog.agents.len(),
        "orchestrations": catalog.orchestrations.len(),
        "projects": catalog.projects.len(),
        "has_errors": catalog.has_errors(),
    })))
}
