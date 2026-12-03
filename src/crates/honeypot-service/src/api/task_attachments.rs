//! Images pasted into the Markdown description of a task (spec §8, "Contenu d'une tâche").
//!
//! The bytes live in the task's `attachments/` folder of the data folder (never in a
//! journal); the folder is the list. The description refers to them as
//! `attachments/<file>`, and the engine copies them next to `task.md` for the agents.

use std::collections::BTreeMap;
use std::io::Write as _;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use honeypot_core::{ProjectId, TaskId};
use honeypot_engine::messages;
use serde::{Deserialize, Serialize};

use super::sessions::attachment_response;
use super::tasks::find_task;
use super::{project_id, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Largest image of a task, in bytes.
pub const MAX_TASK_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;
/// Request body limit: the image plus some slack, so an oversized image gets a JSON 413.
pub const BODY_LIMIT: usize = MAX_TASK_ATTACHMENT_BYTES + 64 * 1024;

const MEDIA_TYPES: [(&str, &[&str]); 4] = [
    ("image/png", &["png"]),
    ("image/jpeg", &["jpg", "jpeg"]),
    ("image/gif", &["gif"]),
    ("image/webp", &["webp"]),
];

#[derive(Serialize)]
pub struct AttachmentView {
    id: String,
    file: String,
    media_type: String,
    size: u64,
    /// Relative link to use in the Markdown: `attachments/<file>`.
    path: String,
    /// The current description contains `path`. Absent from the upload answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    referenced: Option<bool>,
}

#[derive(Serialize)]
pub struct AttachmentList {
    attachments: Vec<AttachmentView>,
}

#[derive(Deserialize)]
pub struct UploadQuery {
    name: Option<String>,
}

/// Checks the project and the task, returns the description and the closed flag.
fn task_state(core: &Core, project: &ProjectId, task: &TaskId) -> ApiResult<(String, bool)> {
    let state = core.project_state(project)?;
    let record = find_task(&state, task)?;
    Ok((record.description.clone(), record.is_closed()))
}

fn view(file: &str, media_type: &str, size: u64, referenced: Option<bool>) -> AttachmentView {
    AttachmentView {
        id: file
            .rsplit_once('.')
            .map_or(file, |(stem, _)| stem)
            .to_owned(),
        file: file.to_owned(),
        media_type: media_type.to_owned(),
        size,
        path: format!("attachments/{file}"),
        referenced,
    }
}

/// A name from the client: its base name, with anything outside `[A-Za-z0-9._-]` turned
/// into `-`, whose extension must match the media type.
fn clean_name(raw: &str, extensions: &[&str]) -> ApiResult<String> {
    let invalid =
        |why: &str| ApiError::new(StatusCode::BAD_REQUEST, "invalid_attachment_name", why);
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if name.is_empty() || name.starts_with('.') || name.contains("..") || name.len() > 200 {
        return Err(invalid("the attachment name is not valid"));
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !extensions.contains(&ext.as_str()) {
        return Err(invalid("the extension does not match the media type"));
    }
    Ok(name)
}

/// `capture-<n>.<ext>` with the smallest free `n`.
fn default_name(dir: &std::path::Path, ext: &str) -> String {
    let taken: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    (1..)
        .map(|n| format!("capture-{n}"))
        .find(|stem| {
            !taken
                .iter()
                .any(|f| f.rsplit_once('.').map_or(f.as_str(), |(s, _)| s) == stem)
        })
        .map(|stem| format!("{stem}.{ext}"))
        .unwrap_or_default()
}

fn ensure_open(core: &Core, project: &ProjectId, task: &TaskId) -> ApiResult<()> {
    let (_, closed) = task_state(core, project, task)?;
    if closed {
        return Err(ApiError::conflict(
            "task_closed",
            "the task is closed: reopen it first",
        ));
    }
    Ok(())
}

/// `POST /projects/{p}/tasks/{t}/attachments[?name=...]`: the body is the image.
pub async fn upload(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<AttachmentView>)> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    ensure_open(core, &project, &task)?;
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let Some((media_type, extensions)) = MEDIA_TYPES.iter().find(|(t, _)| *t == content_type)
    else {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "the image must be image/png, image/jpeg, image/gif or image/webp",
        ));
    };
    if body.len() > MAX_TASK_ATTACHMENT_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "attachment_too_large",
            format!("the image exceeds {MAX_TASK_ATTACHMENT_BYTES} bytes"),
        )
        .with("max", MAX_TASK_ATTACHMENT_BYTES as u64));
    }
    if body.is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "empty_attachment",
            "the image is empty",
        ));
    }
    let dir = core.layout.task_attachments(&project, &task);
    std::fs::create_dir_all(&dir).map_err(ApiError::internal)?;
    let file = match query.name.as_deref().filter(|n| !n.trim().is_empty()) {
        Some(name) => clean_name(name, extensions)?,
        None => default_name(&dir, extensions[0]),
    };
    let path = dir.join(&file);
    // `create_new`: two uploads of the same name never overwrite each other.
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => ApiError::conflict(
                "attachment_exists",
                format!("the task already has an attachment named {file}"),
            ),
            _ => ApiError::internal(e),
        })?;
    if let Err(e) = out.write_all(&body).and_then(|_| out.flush()) {
        drop(out);
        let _ = std::fs::remove_file(&path);
        return Err(ApiError::internal(e));
    }
    Ok((
        StatusCode::CREATED,
        Json(view(&file, media_type, body.len() as u64, None)),
    ))
}

/// `GET /projects/{p}/tasks/{t}/attachments`.
pub async fn list(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<AttachmentList>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let (description, _) = task_state(core, &project, &task)?;
    let dir = core.layout.task_attachments(&project, &task);
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        let Some(media_type) = messages::media_type_of(&file) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            found.insert(file, (media_type, meta.len()));
        }
    }
    let attachments = found
        .into_iter()
        .map(|(file, (media_type, size))| {
            let referenced = description.contains(&format!("attachments/{file}"));
            view(&file, media_type, size, Some(referenced))
        })
        .collect();
    Ok(Json(AttachmentList { attachments }))
}

/// `GET /projects/{p}/tasks/{t}/attachments/{file}`: the image.
pub async fn get(
    State(state): State<AppState>,
    Path((project, task, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    task_state(core, &project, &task)?;
    attachment_response(&core.layout.task_attachments(&project, &task), &file)
}

/// `DELETE /projects/{p}/tasks/{t}/attachments/{file}`.
pub async fn remove(
    State(state): State<AppState>,
    Path((project, task, file)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    ensure_open(core, &project, &task)?;
    let unknown = || ApiError::not_found("unknown_attachment", format!("no attachment {file}"));
    if !messages::is_attachment_name(&file) {
        return Err(unknown());
    }
    std::fs::remove_file(core.layout.task_attachments(&project, &task).join(&file)).map_err(
        |e| match e.kind() {
            std::io::ErrorKind::NotFound => unknown(),
            _ => ApiError::internal(e),
        },
    )?;
    Ok(StatusCode::NO_CONTENT)
}
