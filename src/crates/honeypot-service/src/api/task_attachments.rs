//! Files attached to a task (spec §8, "Contenu d'une tâche"): images pasted into the
//! Markdown description, specs and any other file.
//!
//! The bytes live in the task's `attachments/` folder of the data folder (never in a
//! journal); the folder is the list. The description refers to them as
//! `attachments/<file>`, and the engine copies them next to `task.md` for the agents.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path as FsPath, PathBuf};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use honeypot_core::projection::TaskRecord;
use honeypot_engine::messages;
use serde::{Deserialize, Serialize};

use super::tasks::TaskPath;
use crate::AppState;
use crate::core::{Core, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};

/// Largest attachment of a task, in bytes.
pub const MAX_TASK_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;
/// Request body limit: the file plus some slack, so an oversized file gets a JSON 413.
pub const BODY_LIMIT: usize = MAX_TASK_ATTACHMENT_BYTES + 64 * 1024;

const MEDIA_TYPES: [(&str, &[&str]); 4] = [
    ("image/png", &["png"]),
    ("image/jpeg", &["jpg", "jpeg"]),
    ("image/gif", &["gif"]),
    ("image/webp", &["webp"]),
];

/// Media types of the other files, by extension; anything else is [`OCTET_STREAM`].
const FILE_MEDIA_TYPES: [(&str, &str); 5] = [
    ("md", "text/markdown"),
    ("txt", "text/plain"),
    ("csv", "text/csv"),
    ("json", "application/json"),
    ("pdf", "application/pdf"),
];
const OCTET_STREAM: &str = "application/octet-stream";

#[derive(Serialize)]
pub struct AttachmentView {
    id: String,
    file: String,
    media_type: String,
    size: u64,
    /// Relative link to use in the Markdown: `attachments/<file>`.
    path: String,
    /// The description or something the human wrote shows it. Absent from the upload answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    referenced: Option<bool>,
}

#[derive(Serialize)]
pub struct AttachmentList {
    attachments: Vec<AttachmentView>,
}

#[derive(Deserialize)]
pub struct FileName {
    file: String,
}

#[derive(Deserialize)]
pub struct UploadQuery {
    name: Option<String>,
}

/// Checks the task, returns the description and the closed flag.
fn task_state(core: &Core, path: &TaskPath) -> ApiResult<(String, bool)> {
    let state = path.board(core)?;
    let record = path.find(&state)?;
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

/// The extension of a name, lowercased; empty without one.
fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_image_extension(ext: &str) -> bool {
    MEDIA_TYPES.iter().any(|(_, list)| list.contains(&ext))
}

/// Media type of a stored file, from its name.
fn media_type_of(file: &str) -> &'static str {
    messages::media_type_of(file).unwrap_or_else(|| {
        let ext = extension(file);
        FILE_MEDIA_TYPES
            .iter()
            .find(|(e, _)| *e == ext)
            .map_or(OCTET_STREAM, |(_, media_type)| media_type)
    })
}

/// A Windows device name (`con`, `nul.txt`, `COM1`...): never a file there.
fn is_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || stem
            .strip_prefix("com")
            .or_else(|| stem.strip_prefix("lpt"))
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}

fn invalid_name(why: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "invalid_attachment_name", why)
}

/// A name from the client: its base name, with anything outside `[A-Za-z0-9._-]` turned
/// into `-`.
pub(super) fn clean_name(raw: &str) -> ApiResult<String> {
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
    if name.is_empty()
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains("..")
        || name.len() > 200
        || is_reserved_name(&name)
    {
        return Err(invalid_name("the attachment name is not valid"));
    }
    Ok(name)
}

/// The regular files of the folder whose name does not start with a dot, with their size.
/// This is the list of attachments.
fn stored_files(dir: &FsPath) -> BTreeMap<String, u64> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let meta = entry.metadata().ok()?;
            (meta.is_file() && !file.starts_with('.')).then_some((file, meta.len()))
        })
        .collect()
}

fn unknown(file: &str) -> ApiError {
    ApiError::not_found("unknown_attachment", format!("no attachment {file}"))
}

/// The path of `file` when it is exactly one of the listed files: a name from the URL
/// never reaches the file system otherwise.
fn stored_path(dir: &FsPath, file: &str) -> ApiResult<PathBuf> {
    if file.contains(['/', '\\']) || file.contains("..") || !stored_files(dir).contains_key(file) {
        return Err(unknown(file));
    }
    Ok(dir.join(file))
}

/// `capture-<n>.<ext>` with the smallest free `n`.
fn default_name(dir: &FsPath, ext: &str) -> String {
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

fn ensure_open(core: &Core, path: &TaskPath) -> ApiResult<()> {
    let (_, closed) = task_state(core, path)?;
    if closed {
        return Err(ApiError::conflict(
            "task_closed",
            "the task is closed: reopen it first",
        ));
    }
    Ok(())
}

/// `POST /tasks/{t}/attachments[?name=...]`: the body is the file. An image content type
/// may come without a name; any other file needs one.
pub async fn upload(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<AttachmentView>)> {
    let core = &state.core;
    ensure_open(core, &path)?;
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let image = MEDIA_TYPES.iter().find(|(t, _)| *t == content_type);
    if body.len() > MAX_TASK_ATTACHMENT_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "attachment_too_large",
            format!("the attachment exceeds {MAX_TASK_ATTACHMENT_BYTES} bytes"),
        )
        .with("max", MAX_TASK_ATTACHMENT_BYTES as u64));
    }
    if body.is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "empty_attachment",
            "the attachment is empty",
        ));
    }
    let dir = core.task(&path.task)?.folder.files();
    std::fs::create_dir_all(&dir).map_err(ApiError::internal)?;
    let name = query.name.as_deref().filter(|n| !n.trim().is_empty());
    let (file, media_type) = match (image, name) {
        (Some((media_type, extensions)), Some(name)) => {
            let file = clean_name(name)?;
            if !extensions.contains(&extension(&file).as_str()) {
                return Err(invalid_name("the extension does not match the media type"));
            }
            (file, *media_type)
        }
        (Some((media_type, extensions)), None) => (default_name(&dir, extensions[0]), *media_type),
        (None, Some(name)) => {
            let file = clean_name(name)?;
            if is_image_extension(&extension(&file)) {
                return Err(invalid_name("an image needs its image content type"));
            }
            let media_type = media_type_of(&file);
            (file, media_type)
        }
        (None, None) => return Err(invalid_name("a file that is not an image needs a name")),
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

/// `GET /tasks/{t}/attachments`.
pub async fn list(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<AttachmentList>> {
    let core = &state.core;
    let board = path.board(core)?;
    let record = path.find(&board)?;
    let runtime = core.task(&path.task)?;
    let shown = {
        let _guard = lock(&runtime.documents);
        shown(&runtime, record)?
    };
    let attachments = stored_files(&runtime.folder.files())
        .into_iter()
        .map(|(file, size)| {
            let referenced = shown.contains(&file) || names(&record.description).any(|n| n == file);
            view(&file, media_type_of(&file), size, Some(referenced))
        })
        .collect();
    Ok(Json(AttachmentList { attachments }))
}

/// The files a text shows, as `attachments/<file>`.
fn names(text: &str) -> impl Iterator<Item = &str> {
    text.split("attachments/").skip(1).map(|after| {
        let of_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        let end = after.find(|c| !of_name(c)).unwrap_or(after.len());
        // No name ends with a dot: that one ends the sentence.
        after[..end].trim_end_matches('.')
    })
}

/// The files that something the human wrote shows, beside the description: their points, also the
/// ones they took back or keep for themselves, what they said of the answers, the review they are
/// writing, their notes. The caller holds the documents of the task.
fn shown(runtime: &TaskRuntime, record: &TaskRecord) -> ApiResult<BTreeSet<String>> {
    let folder = &runtime.folder;
    let mine = honeypot_store::private_points(folder).map_err(ApiError::internal)?;
    let draft = honeypot_store::review_draft(folder).map_err(ApiError::internal)?;
    let notes = honeypot_store::private_notes(folder).map_err(ApiError::internal)?;
    let points = record.points.iter();
    let points = points.chain(record.withdrawn.iter().map(|w| &w.point));
    let said = points.flat_map(|point| {
        let opinions = point.rounds.iter().filter_map(|r| r.opinion.as_ref());
        let notes = opinions.filter_map(|opinion| opinion.note.as_ref());
        std::iter::once(&point.text).chain(notes)
    });
    let texts = said
        .chain(mine.iter().map(|point| &point.text))
        .chain(std::iter::once(&draft.message))
        .chain(draft.comments.iter().map(|comment| &comment.text))
        .chain(notes.iter().map(|note| &note.text));
    Ok(texts.flat_map(|t| names(t)).map(str::to_owned).collect())
}

/// `GET /tasks/{t}/attachments/{file}`: the bytes. Anything but an image is sent as a
/// download that browsers neither sniff nor render.
pub async fn get(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Path(FileName { file }): Path<FileName>,
) -> ApiResult<Response> {
    let core = &state.core;
    task_state(core, &path)?;
    let stored = stored_path(&core.task(&path.task)?.folder.files(), &file)?;
    let bytes = std::fs::read(stored).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => unknown(&file),
        _ => ApiError::internal(e),
    })?;
    let media_type = media_type_of(&file);
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
    if messages::media_type_of(&file).is_none() {
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
    }
    Ok(response)
}

/// `DELETE /tasks/{t}/attachments/{file}`.
pub async fn remove(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Path(FileName { file }): Path<FileName>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let runtime = core.task(&path.task)?;
    let _gate = runtime.gate.lock().await;
    // The private texts are written with this lock only.
    let _guard = lock(&runtime.documents);
    if shown(&runtime, path.find(&*path.board(core)?)?)?.contains(&file) {
        return Err(ApiError::conflict(
            "attachment_in_point",
            "a point, an opinion or a draft shows this file",
        ));
    }
    ensure_open(core, &path)?;
    let stored = stored_path(&core.task(&path.task)?.folder.files(), &file)?;
    std::fs::remove_file(stored).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => unknown(&file),
        _ => ApiError::internal(e),
    })?;
    Ok(StatusCode::NO_CONTENT)
}
