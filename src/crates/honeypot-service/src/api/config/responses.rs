//! What the configuration routes answer: diagnostics, saved files, errors.

use crate::error::{ApiError, ApiResult};
use axum::http::StatusCode;
use honeypot_config::usage::{Usage, UserKind};
use honeypot_config::writer::{Located, Saved, WriteError};
use honeypot_config::{Catalog, Severity};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(in crate::api) fn locale(lang: Option<&str>) -> String {
    lang.and_then(honeypot_i18n::normalize_locale)
        .unwrap_or_else(|| honeypot_i18n::DEFAULT_LOCALE.to_owned())
}

fn diagnostic_json(d: &Located, locale: &str) -> Value {
    let args: serde_json::Map<String, Value> = d
        .diagnostic
        .args
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Value::String(v.clone())))
        .collect();
    json!({
        "severity": match d.diagnostic.severity { Severity::Error => "error", Severity::Warning => "warning" },
        "key": d.diagnostic.key,
        "args": args,
        "message": d.diagnostic.message_in(locale),
        "path": d.diagnostic.path,
        "line": d.line,
        "column": d.column,
    })
}

pub(super) fn diagnostics_json(items: &[Located], locale: &str) -> Value {
    Value::Array(items.iter().map(|d| diagnostic_json(d, locale)).collect())
}

pub(in crate::api) fn saved_json(saved: &Saved, locale: &str) -> Value {
    json!({
        "path": saved.path,
        "hash": saved.hash,
        "warnings": diagnostics_json(&saved.warnings, locale),
    })
}

pub(super) fn usage_json(users: &[Usage]) -> Value {
    Value::Array(
        users
            .iter()
            .map(|u| {
                json!({
                    "kind": match u.kind {
                        UserKind::Orchestration => "orchestration",
                        UserKind::Agent => "agent",
                        UserKind::Project => "project",
                    },
                    "name": u.name,
                    "project": u.project,
                    "path": u.path,
                })
            })
            .collect(),
    )
}

pub(in crate::api) fn write_error(e: WriteError, locale: &str) -> ApiError {
    let message = e.to_string();
    match e {
        WriteError::Conflict { current, .. } => {
            ApiError::conflict("config_conflict", message).with("current_hash", current)
        }
        WriteError::Invalid { diagnostics, .. } => ApiError::invalid("invalid_config", message)
            .with("diagnostics", diagnostics_json(&diagnostics, locale)),
        WriteError::Exists(_) => ApiError::conflict("config_exists", message),
        WriteError::NotFound(_) => ApiError::not_found("config_not_found", message),
        WriteError::InvalidName(_) => ApiError::invalid("invalid_name", message),
        WriteError::UnknownTemplate(_) => ApiError::invalid("unknown_template", message),
        WriteError::UnknownRule(_) => ApiError::not_found("unknown_rule", message),
        WriteError::RepoInsideHome(_) => ApiError::conflict("repo_inside_project", message),
        WriteError::Io { .. } => ApiError::internal(message),
    }
}

pub(super) fn unknown_project(p: &str) -> ApiError {
    ApiError::not_found(
        "unknown_project",
        format!("no project {p} in the root folder"),
    )
}

pub(super) fn check_project(catalog: &Catalog, project: Option<&str>) -> ApiResult<()> {
    match project {
        Some(p) if !catalog.projects.contains_key(p) => Err(unknown_project(p)),
        _ => Ok(()),
    }
}

pub(in crate::api) fn bad_request(message: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "bad_request", message)
}

/// The project a file lives in (`None` = root level).
pub(super) fn location_of(catalog: &Catalog, path: &Path) -> Option<String> {
    catalog
        .projects
        .iter()
        .find(|(_, e)| path.starts_with(&e.home_dir))
        .map(|(k, _)| k.clone())
}

/// Location and path of the agent `name` seen from `project`.
pub(super) fn agent_file(
    catalog: &Catalog,
    project: Option<&str>,
    name: &str,
) -> Option<(Option<String>, PathBuf)> {
    let path = catalog.agents_for(project).get(name)?.path.clone();
    Some((location_of(catalog, &path), path))
}

/// Location and path of the orchestration `name` seen from `project`.
pub(super) fn orchestration_file(
    catalog: &Catalog,
    project: Option<&str>,
    name: &str,
) -> Option<(Option<String>, PathBuf)> {
    let path = catalog.orchestrations_for(project).get(name)?.path.clone();
    Some((location_of(catalog, &path), path))
}

pub(super) fn not_found(kind: &str, name: &str) -> ApiError {
    ApiError::not_found("config_not_found", format!("no {kind} {name}"))
}

#[derive(Deserialize)]
pub struct LangQuery {
    pub(in crate::api) lang: Option<String>,
}
