//! Routes of the agents.

use crate::AppState;
use crate::api::{ApiJson, ApiQuery};
use crate::error::ApiResult;
use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use honeypot_config::model::AgentDef;
use honeypot_config::usage::{self};
use honeypot_config::writer::NewAgent;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

use super::{
    ItemQuery, LangQuery, agent_file, bad_request, blocking, check_project, delete_item, item_json,
    locale, not_found, saved_json, touched, usage_json, write_error,
};

pub async fn get_agent(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let view = q.project.as_deref();
        check_project(&catalog, view)?;
        let agents = catalog.agents_for(view);
        let file = agents
            .get(name.as_str())
            .ok_or_else(|| not_found("agent", &name))?;
        let used_by = usage::agent_users(&catalog, &file.path);
        item_json(&catalog, view, &name, file, &used_by).map(Json)
    })
    .await
}

pub async fn agent_used_by(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    let catalog = state.core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let (_, path) = agent_file(&catalog, q.project.as_deref(), &name)
        .ok_or_else(|| not_found("agent", &name))?;
    Ok(Json(usage_json(&usage::agent_users(&catalog, &path))))
}

#[derive(Deserialize)]
pub struct CreateAgent {
    project: Option<String>,
    name: Option<String>,
    definition: Option<AgentDef>,
    template: Option<String>,
    from: Option<String>,
    from_project: Option<String>,
}

pub async fn create_agent(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<CreateAgent>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let project = body.project.as_deref();
        check_project(&catalog, project)?;
        let new = match (body.definition, body.template, body.from) {
            (Some(def), None, None) => NewAgent::Definition(Box::new(def)),
            (None, Some(template), None) => NewAgent::Template {
                template,
                name: body.name.ok_or_else(|| bad_request("name is required"))?,
            },
            (None, None, Some(from)) => {
                let seen_from = body.from_project.as_deref().or(project);
                let (_, path) = agent_file(&catalog, seen_from, &from)
                    .ok_or_else(|| not_found("agent", &from))?;
                NewAgent::Duplicate {
                    from: path,
                    name: body.name.ok_or_else(|| bad_request("name is required"))?,
                }
            }
            _ => {
                return Err(bad_request(
                    "give exactly one of definition, template or from",
                ));
            }
        };
        let saved = core
            .write_root(|w| {
                let saved = w.create_agent(project, new)?;
                let name = file_stem(&saved.path);
                let t = touched("agent", &name, project, &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok((StatusCode::CREATED, Json(saved_json(&saved, &locale))))
    })
    .await
}

pub(super) fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[derive(Deserialize)]
pub struct PutAgent {
    hash: String,
    definition: AgentDef,
}

pub async fn put_agent(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
    ApiJson(body): ApiJson<PutAgent>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        check_project(&catalog, q.project.as_deref())?;
        let (location, path) = agent_file(&catalog, q.project.as_deref(), &name)
            .ok_or_else(|| not_found("agent", &name))?;
        let saved = core
            .write_root(|w| {
                let saved =
                    w.update_agent(location.as_deref(), &path, &body.hash, &body.definition)?;
                let t = touched("agent", &name, location.as_deref(), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

pub async fn delete_agent(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| delete_item(core, "agent", &name, &q)).await
}
