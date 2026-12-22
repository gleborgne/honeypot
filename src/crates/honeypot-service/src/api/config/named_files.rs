//! What agents and orchestrations share: a file found by name, read and deleted.

use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use axum::Json;
use honeypot_config::usage::{self, Usage};
use honeypot_config::writer::{self, read_text};
use honeypot_config::{Catalog, ConfigFile};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    agent_file, check_project, locale, location_of, not_found, orchestration_file, touched,
    usage_json, write_error,
};

#[derive(Deserialize)]
pub struct ItemQuery {
    pub(super) project: Option<String>,
    pub(super) lang: Option<String>,
    /// Delete: hash of the file read (optional).
    hash: Option<String>,
    /// Delete even when something uses it.
    #[serde(default)]
    force: bool,
}

/// `GET` of one agent or orchestration file.
pub(super) fn item_json<T: serde::Serialize>(
    catalog: &Catalog,
    view: Option<&str>,
    name: &str,
    file: &ConfigFile<T>,
    used_by: &[Usage],
) -> ApiResult<Value> {
    let text = read_text(&file.path)
        .map_err(ApiError::internal)?
        .ok_or_else(|| not_found("file", name))?;
    let location = location_of(catalog, &file.path);
    let scope = if view.is_some() && location.as_deref() == view {
        "project"
    } else {
        "root"
    };
    Ok(json!({
        "name": name,
        "scope": scope,
        "project": location,
        "path": file.path,
        "hash": text.hash,
        "text": text.text,
        "definition": serde_json::to_value(&file.value).unwrap_or(Value::Null),
        "used_by": usage_json(used_by),
    }))
}

/// Deletes an agent or orchestration file, refusing while something uses it (unless forced).
pub(super) fn delete_item(
    core: &Core,
    kind: &'static str,
    name: &str,
    q: &ItemQuery,
) -> ApiResult<Json<Value>> {
    let catalog = core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let found = match kind {
        "agent" => agent_file(&catalog, q.project.as_deref(), name),
        _ => orchestration_file(&catalog, q.project.as_deref(), name),
    };
    let (location, path) = found.ok_or_else(|| not_found(kind, name))?;
    let used_by = match kind {
        "agent" => usage::agent_users(&catalog, &path),
        _ => usage::orchestration_users(&catalog, &path),
    };
    if !used_by.is_empty() && !q.force {
        return Err(ApiError::conflict(
            "config_in_use",
            format!("{kind} {name} is used by {} file(s)", used_by.len()),
        )
        .with("used_by", usage_json(&used_by)));
    }
    let locale = locale(q.lang.as_deref());
    core.write_root(|_| {
        writer::remove_file(&path, q.hash.as_deref())?;
        let mut t = touched(kind, name, location.as_deref(), &path);
        t.exists = false;
        Ok(((), t))
    })
    .map_err(|e| write_error(e, &locale))?;
    Ok(Json(
        json!({ "path": path, "used_by": usage_json(&used_by) }),
    ))
}
