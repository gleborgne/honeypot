//! Routes of the orchestrations.

use crate::AppState;
use crate::api::{ApiJson, ApiQuery};
use crate::core::Core;
use crate::error::ApiResult;
use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use honeypot_config::Catalog;
use honeypot_config::usage::{self};
use honeypot_config::writer::{Located, NewOrchestration, RootWriter};
use honeypot_core::ProjectId;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

use super::{
    ItemQuery, LangQuery, bad_request, blocking, check_project, delete_item, diagnostics_json,
    file_stem, item_json, locale, not_found, orchestration_file, saved_json, touched, usage_json,
    write_error,
};

pub async fn get_orchestration(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let view = q.project.as_deref();
        check_project(&catalog, view)?;
        let orchestrations = catalog.orchestrations_for(view);
        let file = orchestrations
            .get(name.as_str())
            .ok_or_else(|| not_found("orchestration", &name))?;
        let used_by = usage::orchestration_users(&catalog, &file.path);
        let mut item = item_json(&catalog, view, &name, file, &used_by)?;
        item["tasks"] = orchestration_tasks(core, &catalog, &file.path);
        Ok(Json(item))
    })
    .await
}

/// The open tasks that run the orchestration at `path`: their latest execution uses it, or a
/// launch is planned with it. Only in the projects where that file is the one seen by name.
fn orchestration_tasks(core: &Core, catalog: &Catalog, path: &Path) -> Value {
    let mut out = Vec::new();
    for project in catalog.projects.keys() {
        let orchestrations = catalog.orchestrations_for(Some(project.as_str()));
        let Some((&name, _)) = orchestrations.iter().find(|(_, f)| f.path == path) else {
            continue;
        };
        let id = ProjectId::from(project.as_str());
        let Ok(state) = core.project_board(&id) else {
            continue;
        };
        for (task, record) in state.of_project(&id) {
            if record.is_closed() {
                continue;
            }
            let runs = record
                .executions
                .last()
                .is_some_and(|e| e.orchestration == name);
            let planned = state
                .scheduled
                .get(task)
                .is_some_and(|s| s.orchestration == name);
            if runs || planned {
                out.push(json!({ "project": project, "id": task, "title": record.title }));
            }
        }
    }
    Value::Array(out)
}

pub async fn orchestration_used_by(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    let catalog = state.core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let (_, path) = orchestration_file(&catalog, q.project.as_deref(), &name)
        .ok_or_else(|| not_found("orchestration", &name))?;
    Ok(Json(usage_json(&usage::orchestration_users(
        &catalog, &path,
    ))))
}

#[derive(Deserialize)]
pub struct CreateOrchestration {
    project: Option<String>,
    name: Option<String>,
    text: Option<String>,
    template: Option<String>,
    agent: Option<String>,
    from: Option<String>,
    from_project: Option<String>,
}

pub async fn create_orchestration(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<CreateOrchestration>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let project = body.project.as_deref();
        check_project(&catalog, project)?;
        let new = match (body.text, body.template, body.from) {
            (Some(text), None, None) => NewOrchestration::Text(text),
            (None, Some(template), None) => NewOrchestration::Template {
                template,
                name: body.name.ok_or_else(|| bad_request("name is required"))?,
                agent: body.agent,
            },
            (None, None, Some(from)) => {
                let seen_from = body.from_project.as_deref().or(project);
                let (_, path) = orchestration_file(&catalog, seen_from, &from)
                    .ok_or_else(|| not_found("orchestration", &from))?;
                NewOrchestration::Duplicate {
                    from: path,
                    name: body.name.ok_or_else(|| bad_request("name is required"))?,
                }
            }
            _ => return Err(bad_request("give exactly one of text, template or from")),
        };
        let saved = core
            .write_root(|w| {
                let saved = w.create_orchestration(project, new)?;
                let name = file_stem(&saved.path);
                let t = touched("orchestration", &name, project, &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok((StatusCode::CREATED, Json(saved_json(&saved, &locale))))
    })
    .await
}

#[derive(Deserialize)]
pub struct PutOrchestration {
    hash: String,
    text: String,
}

pub async fn put_orchestration(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
    ApiJson(body): ApiJson<PutOrchestration>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        check_project(&catalog, q.project.as_deref())?;
        let (location, path) = orchestration_file(&catalog, q.project.as_deref(), &name)
            .ok_or_else(|| not_found("orchestration", &name))?;
        let saved = core
            .write_root(|w| {
                let saved =
                    w.update_orchestration(location.as_deref(), &path, &body.hash, &body.text)?;
                let t = touched("orchestration", &name, location.as_deref(), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

#[derive(Deserialize)]
pub struct ValidateBody {
    project: Option<String>,
    /// The orchestration being edited, `None` for a new one.
    name: Option<String>,
    text: String,
}

pub async fn validate_orchestration(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<ValidateBody>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let view = body.project.as_deref();
        check_project(&catalog, view)?;
        let existing = body
            .name
            .as_deref()
            .and_then(|n| orchestration_file(&catalog, view, n));
        let (location, path) = match existing {
            Some((location, path)) => (location, Some(path)),
            None => (body.project.clone(), None),
        };
        let writer = RootWriter::new(&core.root, &catalog);
        let diagnostics =
            writer.check_orchestration_text(location.as_deref(), path.as_deref(), &body.text);
        Ok(Json(json!({
            "valid": !diagnostics.iter().any(Located::is_error),
            "diagnostics": diagnostics_json(&diagnostics, &locale),
        })))
    })
    .await
}

pub async fn delete_orchestration(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        delete_item(core, "orchestration", &name, &q)
    })
    .await
}
