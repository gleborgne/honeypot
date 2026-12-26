//! The versions of a document, and the last one the human read.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::{DocumentKind, ExecutionId, StepId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ActorView, Names, document, name_of, unknown_version, with_documents};
use crate::AppState;
use crate::api::visit;
use crate::api::{ApiJson, task_id};
use crate::error::ApiResult;

#[derive(Serialize)]
pub struct VersionView {
    version: u32,
    at: Timestamp,
    by: ActorView,
    kind: DocumentKind,
    title: String,
    summary: String,
    execution: Option<ExecutionId>,
    step: Option<StepId>,
    code: Option<String>,
}

/// `GET /tasks/{t}/documents/{name}/versions`, the last one first.
pub async fn list(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
) -> ApiResult<Json<Vec<VersionView>>> {
    let core = &state.core;
    with_documents(core, &task_id(task), |_, state| {
        let record = document(state, &name_of(&name)?)?;
        let mut names = Names::new(core);
        let views = record.versions.iter().rev().map(|v| VersionView {
            version: v.version,
            at: v.at,
            by: names.view(&v.by),
            kind: v.kind,
            title: v.title.clone(),
            summary: v.summary.clone(),
            execution: v.execution.clone(),
            step: v.step.clone(),
            code: v.code.clone(),
        });
        Ok(Json(views.collect()))
    })
}

#[derive(Deserialize)]
pub struct ReadBody {
    version: u32,
}

/// `POST /tasks/{t}/documents/{name}/read`: the human read this version. The mark never goes
/// back: an old version opened again changes nothing.
pub async fn mark_read(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<ReadBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let task = task_id(task);
    let name = with_documents(core, &task, |_, state| {
        let name = name_of(&name)?;
        let last = document(state, &name)?.version;
        if (1..=last).contains(&body.version) {
            Ok(name)
        } else {
            Err(unknown_version(&name, body.version))
        }
    })?;
    visit::change(core, |visit| {
        visit.read_document(&task, &name, body.version);
    })?;
    Ok(StatusCode::NO_CONTENT)
}
