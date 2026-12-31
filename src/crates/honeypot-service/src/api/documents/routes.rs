//! The HTTP routes of documents and notes.

use crate::AppState;
use crate::api::task_search::{report_changes, report_of};
use crate::api::{ApiJson, ApiQuery, task_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse as _, Response};
use honeypot_core::pictures::{is_kept_name, media_type};
use honeypot_core::projection::TaskState;
use honeypot_core::{Actor, AgentRef, DocumentKind, ItemStatus, TaskEvent, TaskId};
use honeypot_engine::documents::MAX_DOCUMENT_BYTES;
use honeypot_engine::notes;
use honeypot_engine::{ItemKey, NewDocument};
use honeypot_harness::UserMessage;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{
    ActorView, DocumentDetail, DocumentView, Names, check_content, clean, detail, document,
    is_same, item, line_of, name_of, stale, store_version, text_of, with_documents,
};

/// `GET /tasks/{t}/documents`, the last changed first.
pub async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<DocumentView>>> {
    let core = &state.core;
    let task = task_id(task);
    with_documents(core, &task, |_, state| {
        let mut names = Names::new(core);
        let report = report_of(core, state);
        let mut views: Vec<DocumentView> = state
            .documents
            .iter()
            .map(|(name, d)| {
                let mut view = DocumentView::new(&mut names, &task, name, d);
                if report == Some(name) {
                    view.latest_report = true;
                    view.changes_since = report_changes(core, state, d);
                }
                view
            })
            .collect();
        views.sort_by_key(|d| std::cmp::Reverse(d.updated_at));
        Ok(Json(views))
    })
}

#[derive(Debug, Default, Deserialize)]
pub struct VersionQuery {
    #[serde(default)]
    version: Option<u32>,
}

/// `GET /tasks/{t}/documents/{name}[?version=n]`.
pub async fn get(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiQuery(query): ApiQuery<VersionQuery>,
) -> ApiResult<Json<DocumentDetail>> {
    let core = &state.core;
    let task = task_id(task);
    with_documents(core, &task, |runtime, state| {
        detail(core, &task, runtime, state, &name_of(&name)?, query.version).map(Json)
    })
}

/// `GET /tasks/{t}/pictures/{file}`: a picture its documents show.
pub async fn picture(
    State(state): State<AppState>,
    Path((task, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let unknown = || ApiError::not_found("unknown_picture", format!("no picture {file}"));
    if !is_kept_name(&file) {
        return Err(unknown());
    }
    let runtime = state.core.task(&task_id(task))?;
    let bytes = tokio::fs::read(runtime.folder.document_pictures().join(&file))
        .await
        .map_err(|_| unknown())?;
    let headers = [
        (header::CONTENT_TYPE, media_type(&file)),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok((headers, bytes).into_response())
}

/// Largest body of `PUT /tasks/{t}/documents/{name}`: the text, escaped as JSON.
pub const BODY_LIMIT: usize = 3 * MAX_DOCUMENT_BYTES;

#[derive(Deserialize)]
pub struct WriteDocument {
    content: String,
    /// Kept when absent; required for a new document.
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    kind: Option<DocumentKind>,
    /// The version the human edited. Required when the document exists.
    #[serde(default)]
    based_on: Option<u32>,
}

/// `PUT /tasks/{t}/documents/{name}`: the human writes a document or edits one.
pub async fn put(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<WriteDocument>,
) -> ApiResult<Json<DocumentDetail>> {
    let core = &state.core;
    let task = task_id(task);
    with_documents(core, &task, |runtime, state| {
        let name = name_of(&name)?;
        let current = state.documents.get(&name);
        if let Some(record) = current
            && body.based_on != Some(record.version)
        {
            return Err(stale(
                record,
                format!("the document {name} is at version {}", record.version),
            ));
        }
        let kept = |new: Option<String>, old: Option<&String>| {
            clean(new).or_else(|| old.cloned()).unwrap_or_default()
        };
        let new = NewDocument {
            kind: body
                .kind
                .or(current.map(|r| r.kind))
                .unwrap_or(DocumentKind::Other),
            title: kept(body.title, current.map(|r| &r.title)),
            summary: kept(body.summary, current.map(|r| &r.summary)),
            text: body.content,
            name,
            ..NewDocument::default()
        };
        check_content(&new)?;
        let same = match current {
            Some(record) => {
                let text = text_of(runtime, &new.name, record.version)?;
                is_same(record, &new, &text)
            }
            None => false,
        };
        let name = new.name.clone();
        if !same {
            let version = current.map_or(1, |r| r.version + 1);
            store_version(core, &task, runtime, Actor::Human, version, new)?;
        }
        detail(core, &task, runtime, &runtime.state(), &name, None).map(Json)
    })
}

/// Tells the agent in charge what the human says about an item; when it is over, the nearest
/// one above it that still works, then the author of the document.
fn tell(core: &Core, task: &TaskId, key: &ItemKey, text: &str) -> Option<AgentRef> {
    let state = core.task(task).ok()?.state();
    let record = document(&state, &key.document).ok()?;
    let item = record.item(&key.item)?;
    let message = format!(
        "The user says about the item `{key}` ({}), now `{}`:\n\n{text}",
        item.title,
        item.status.as_str()
    );
    let first = [
        item.agent.as_ref(),
        record.updated_by.agent(),
        record.author.agent(),
    ];
    first
        .into_iter()
        .flatten()
        .flat_map(|agent| line_of(core, task, agent))
        .find(|agent| {
            let sent = core.engine.send_message(
                &agent.execution,
                &agent.agent,
                UserMessage::text(message.clone()),
                false,
            );
            sent.is_ok()
        })
}

#[derive(Serialize)]
pub struct ItemChanged {
    /// The agent that got the message; `null` when nobody works on it any more.
    delivered_to: Option<ActorView>,
    document: DocumentDetail,
}

fn item_changed(
    core: &Core,
    task: &TaskId,
    key: &ItemKey,
    message: Option<&str>,
) -> ApiResult<Json<ItemChanged>> {
    let told = message.and_then(|text| tell(core, task, key, text));
    let document = with_documents(core, task, |runtime, state| {
        detail(core, task, runtime, state, &key.document, None)
    })?;
    Ok(Json(ItemChanged {
        delivered_to: told.map(|a| Names::new(core).view(&Actor::Agent(a))),
        document,
    }))
}

#[derive(Deserialize)]
pub struct ItemBody {
    status: ItemStatus,
    #[serde(default)]
    note: Option<String>,
}

/// `POST /tasks/{t}/documents/{name}/items/{item}`: the human decides about an item.
pub async fn set_item(
    State(state): State<AppState>,
    Path((task, name, id)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<ItemBody>,
) -> ApiResult<Json<ItemChanged>> {
    let core = &state.core;
    let task = task_id(task);
    let note = clean(body.note);
    if body.status == ItemStatus::Dropped && note.is_none() {
        return Err(ApiError::invalid("note_required", "give the reason"));
    }
    let key = with_documents(core, &task, |_, state| {
        let key = key_of(state, &name, id)?;
        let event = TaskEvent::ItemUpdated {
            document: key.document.clone(),
            item: key.item.clone(),
            status: body.status,
            by: Actor::Human,
            note: note.clone(),
            agent: None,
        };
        core.append_task(&task, event)?;
        Ok(key)
    })?;
    // A proof or a check needs no answer; work given back or dropped changes what they do.
    let message = match body.status {
        ItemStatus::Todo | ItemStatus::Doing | ItemStatus::Dropped => note.as_deref(),
        ItemStatus::Done | ItemStatus::Verified => None,
    };
    item_changed(core, &task, &key, message)
}

#[derive(Deserialize)]
pub struct CommentBody {
    text: String,
}

/// `POST /tasks/{t}/documents/{name}/items/{item}/comments`.
pub async fn comment(
    State(state): State<AppState>,
    Path((task, name, id)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<CommentBody>,
) -> ApiResult<Json<ItemChanged>> {
    let core = &state.core;
    let task = task_id(task);
    let text = clean(Some(body.text))
        .ok_or_else(|| ApiError::invalid("empty_message", "the comment is empty"))?;
    let key = with_documents(core, &task, |_, state| {
        let key = key_of(state, &name, id)?;
        let event = TaskEvent::ItemCommented {
            document: key.document.clone(),
            item: key.item.clone(),
            text: text.clone(),
            by: Actor::Human,
        };
        core.append_task(&task, event)?;
        Ok(key)
    })?;
    item_changed(core, &task, &key, Some(&text))
}

/// The item of a URL, spelled as journaled.
fn key_of(state: &TaskState, name: &str, id: String) -> ApiResult<ItemKey> {
    let mut key = ItemKey {
        document: name_of(name)?,
        item: id,
    };
    // Not the points of the human: they change them from the task.
    document(state, &key.document)?;
    key.item = item(state, &key, &[])?.id.clone();
    Ok(key)
}

#[derive(Serialize)]
pub struct NotesView {
    topic: String,
    updated_at: Option<Timestamp>,
    text: String,
}

/// `GET /tasks/{t}/notes`: what the agents of the task wrote for each other.
pub async fn notes(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<NotesView>>> {
    let dir = state.core.task(&task_id(task))?.folder.notes();
    let mut views = Vec::new();
    for topic in notes::topics(&dir) {
        views.push(NotesView {
            text: notes::topic_text(&dir, &topic.topic).map_err(ApiError::internal)?,
            topic: topic.topic,
            updated_at: topic.updated_at,
        });
    }
    Ok(Json(views))
}
