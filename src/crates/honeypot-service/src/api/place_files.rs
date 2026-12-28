//! The files of the places of a task: folders, search, texts, diffs, and the texts the human
//! saves. The paths of the clients are checked by `honeypot_workspace::place_files`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse as _, Response};
use honeypot_workspace::place_files::{self, Content, PlaceFileError};
use serde::{Deserialize, Serialize};

use super::config::blocking;
use super::places::{PlacePath, check_open, find_place, git_error, open_repo, task_places};
use super::{ApiJson, ApiQuery, task_id};
use crate::AppState;
use crate::core::Frame;
use crate::error::{ApiError, ApiResult};

/// Files a search answers.
const MAX_FOUND: usize = 200;
/// Two texts of a file, in JSON: each character may take six (`\\u001b`), rarely more than two.
pub const SAVE_BODY_LIMIT: usize = 6 * place_files::MAX_FILE_BYTES as usize;

#[derive(Deserialize)]
pub struct FileQuery {
    /// Relative to the place, with `/`; empty for the place itself.
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
pub struct FindQuery {
    #[serde(default)]
    query: String,
}

#[derive(Deserialize)]
pub struct SaveBody {
    /// The text the human started from.
    was: String,
    text: String,
}

#[derive(Serialize)]
pub struct Folder {
    entries: Vec<EntryView>,
}

#[derive(Serialize)]
struct EntryView {
    name: String,
    path: String,
    is_dir: bool,
    ignored: bool,
}

#[derive(Serialize)]
pub struct Found {
    files: Vec<FoundFile>,
}

#[derive(Serialize)]
struct FoundFile {
    place: String,
    path: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileView {
    Text { text: String },
    Binary,
    TooLarge { size: u64 },
    Missing,
}

fn file_error(error: PlaceFileError) -> ApiError {
    match error {
        PlaceFileError::Refused(_) => ApiError::invalid("invalid_path", error.to_string()),
        PlaceFileError::Changed => ApiError::conflict("file_changed", error.to_string()),
        PlaceFileError::NotText => ApiError::invalid("file_not_text", error.to_string()),
        PlaceFileError::Io(e) => ApiError::conflict("file_unreadable", e.to_string()),
    }
}

/// `GET /tasks/{t}/places/{p}/folder?path=`.
pub async fn folder(
    State(state): State<AppState>,
    Path(at): Path<PlacePath>,
    ApiQuery(query): ApiQuery<FileQuery>,
) -> ApiResult<Json<Folder>> {
    blocking(&state, move |core| {
        let place = find_place(core, &task_id(at.task), &at.place)?;
        let entries = place_files::list_folder(&place.dir, &query.path)
            .map_err(file_error)?
            .ok_or_else(|| {
                let why = format!("no folder {:?} in this place", query.path);
                ApiError::not_found("unknown_folder", why)
            })?;
        let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        // Only a hint: the folder shows without it.
        let ignored = open_repo(&place)
            .ok()
            .and_then(|repo| repo.ignored(&paths).ok())
            .unwrap_or_default();
        let entries = entries
            .into_iter()
            .map(|e| EntryView {
                ignored: ignored.contains(&e.path),
                name: e.name,
                path: e.path,
                is_dir: e.is_dir,
            })
            .collect();
        Ok(Json(Folder { entries }))
    })
    .await
}

/// `GET /tasks/{t}/files?query=`.
pub async fn find(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<FindQuery>,
) -> ApiResult<Json<Found>> {
    blocking(&state, move |core| {
        let text = query.query.trim();
        let mut files = Vec::new();
        for place in task_places(core, &task_id(task))? {
            let left = MAX_FOUND - files.len();
            if left == 0 {
                break;
            }
            // A repository git cannot read hides nothing of the others.
            let found = if place.is_git {
                open_repo(&place)
                    .ok()
                    .and_then(|repo| repo.find_files(text, left).ok())
                    .unwrap_or_default()
            } else {
                place_files::find_files(&place.dir, text, left)
            };
            files.extend(found.into_iter().map(|path| FoundFile {
                place: place.id.clone(),
                path,
            }));
        }
        Ok(Json(Found { files }))
    })
    .await
}

/// `GET /tasks/{t}/places/{p}/file?path=`.
pub async fn file(
    State(state): State<AppState>,
    Path(at): Path<PlacePath>,
    ApiQuery(query): ApiQuery<FileQuery>,
) -> ApiResult<Json<FileView>> {
    blocking(&state, move |core| {
        let place = find_place(core, &task_id(at.task), &at.place)?;
        let content = place_files::read_file(&place.dir, &query.path).map_err(file_error)?;
        Ok(Json(match content {
            Content::Text(text) => FileView::Text { text },
            Content::Binary => FileView::Binary,
            Content::TooLarge(size) => FileView::TooLarge { size },
            Content::Missing => FileView::Missing,
        }))
    })
    .await
}

/// `PUT /tasks/{t}/places/{p}/file?path=`: the text of a file that exists, if it still holds
/// what the human read.
pub async fn save(
    State(state): State<AppState>,
    Path(at): Path<PlacePath>,
    ApiQuery(query): ApiQuery<FileQuery>,
    ApiJson(body): ApiJson<SaveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    blocking(&state, move |core| {
        let task = task_id(at.task);
        check_open(core, &task)?;
        let place = find_place(core, &task, &at.place)?;
        place_files::write_file(&place.dir, &query.path, &body.was, &body.text)
            .map_err(file_error)?;
        if let Ok(runtime) = core.task(&task) {
            runtime.places.invalidate();
        }
        core.publish(Frame::PlacesChanged { task });
        Ok(Json(serde_json::json!({})))
    })
    .await
}

/// `GET /tasks/{t}/places/{p}/diff?path=`: a unified diff, empty when nothing changed.
pub async fn diff(
    State(state): State<AppState>,
    Path(at): Path<PlacePath>,
    ApiQuery(query): ApiQuery<FileQuery>,
) -> ApiResult<Response> {
    let text = blocking(&state, move |core| {
        let place = find_place(core, &task_id(at.task), &at.place)?;
        // Git gets the path as it was asked for, once it is known to stay in the place.
        place_files::resolve(&place.dir, &query.path).map_err(file_error)?;
        if query.path.is_empty() || !place.is_git {
            return Ok(String::new());
        }
        open_repo(&place)?.file_diff(&query.path).map_err(git_error)
    })
    .await?;
    let mut response = text.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    Ok(response)
}
