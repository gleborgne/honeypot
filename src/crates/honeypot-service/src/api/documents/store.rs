//! Versions of a document on disk, and the edits made with another editor.

use crate::core::{Core, TaskRuntime};
use crate::error::{ApiError, ApiResult};
use honeypot_core::projection::TaskState;
use honeypot_core::{Actor, DocumentRecord, TaskEvent, TaskId};
use honeypot_engine::NewDocument;
use honeypot_engine::documents::{DocumentPicture, MAX_DOCUMENT_BYTES};
use std::path::Path as FsPath;

use super::{still_open, tries_left};

/// Replaces a file in one go.
fn write_file(path: &FsPath, text: &str) -> ApiResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(ApiError::internal)?;
    }
    let temp = path.with_extension("md.tmp");
    std::fs::write(&temp, text).map_err(ApiError::internal)?;
    std::fs::rename(&temp, path).map_err(ApiError::internal)
}

/// Named after their content: one already there is the same.
fn keep_pictures(runtime: &TaskRuntime, pictures: &[DocumentPicture]) -> ApiResult<()> {
    let folder = runtime.folder.document_pictures();
    for picture in pictures {
        let path = folder.join(&picture.file);
        if !path.is_file() {
            std::fs::create_dir_all(&folder).map_err(ApiError::internal)?;
            let temp = path.with_extension("tmp");
            std::fs::write(&temp, &picture.bytes).map_err(ApiError::internal)?;
            std::fs::rename(&temp, &path).map_err(ApiError::internal)?;
        }
    }
    Ok(())
}

/// An editor that only changed the line endings changed nothing.
pub(crate) fn same_text(a: &str, b: &str) -> bool {
    a == b || a.lines().eq(b.lines())
}

/// Files first, journal last: a version that is journaled always has its text.
pub(super) fn store_version(
    core: &Core,
    task: &TaskId,
    runtime: &TaskRuntime,
    by: Actor,
    version: u32,
    new: NewDocument,
) -> ApiResult<()> {
    keep_pictures(runtime, &new.pictures)?;
    write_file(
        &runtime.folder.document_version(&new.name, version),
        &new.text,
    )?;
    write_file(&runtime.folder.document(&new.name), &new.text)?;
    // Not said: the questions nobody answered yet are still asked.
    let questions = new.questions.unwrap_or_else(|| {
        runtime.read(|state| {
            state
                .documents
                .get(&new.name)
                .map(still_open)
                .unwrap_or_default()
        })
    });
    let tries = new.tries.unwrap_or_else(|| {
        runtime
            .read(|state| state.documents.get(&new.name).map(tries_left))
            .unwrap_or_default()
    });
    let event = TaskEvent::DocumentPublished {
        document: new.name,
        kind: new.kind,
        title: new.title,
        summary: new.summary,
        version,
        execution: by.agent().map(|a| a.execution.clone()),
        by,
        items: new.items,
        step: new.step,
        code: new.code,
        questions,
        tries,
    };
    core.append_task(task, event)?;
    Ok(())
}

/// Takes in what the human changed in the files. The caller holds the lock of the documents.
pub(super) fn adopt_edits(
    core: &Core,
    task: &TaskId,
    runtime: &TaskRuntime,
) -> ApiResult<TaskState> {
    let state = runtime.state();
    if state.deleting {
        return Err(crate::api::tasks::unknown_task(task));
    }
    let mut changed = false;
    for (name, record) in &state.documents {
        let latest = runtime.folder.document(name);
        let version = runtime.folder.document_version(name, record.version);
        let Ok(known) = std::fs::read_to_string(&version) else {
            tracing::warn!(document = %name, version = record.version, "a version has no text");
            continue;
        };
        let text = match std::fs::read_to_string(&latest) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                write_file(&latest, &known)?;
                continue;
            }
            // Being written, or not text any more: the last version stands.
            Err(e) => {
                tracing::warn!(document = %name, error = %e, "cannot read a document");
                continue;
            }
        };
        if same_text(&text, &known) || text.len() > MAX_DOCUMENT_BYTES {
            continue;
        }
        let new = NewDocument {
            name: name.clone(),
            kind: record.kind,
            title: record.title.clone(),
            summary: record.summary.clone(),
            text,
            ..NewDocument::default()
        };
        store_version(core, task, runtime, Actor::Human, record.version + 1, new)?;
        changed = true;
    }
    Ok(if changed { runtime.state() } else { state })
}

pub(super) fn text_of(runtime: &TaskRuntime, name: &str, version: u32) -> ApiResult<String> {
    std::fs::read_to_string(runtime.folder.document_version(name, version)).map_err(|e| {
        match e.kind() {
            std::io::ErrorKind::NotFound => unknown_version(name, version),
            _ => ApiError::internal(e),
        }
    })
}

pub(super) fn unknown_version(name: &str, version: u32) -> ApiError {
    ApiError::not_found(
        "unknown_document_version",
        format!("the document {name} has no version {version}"),
    )
}

/// The document as its version `version` was published, read from the journal of the task.
pub(super) fn as_published(
    runtime: &TaskRuntime,
    name: &str,
    version: u32,
) -> ApiResult<DocumentRecord> {
    let events = honeypot_store::read_from::<TaskEvent>(runtime.folder.events(), 1)?;
    TaskState::document_as_published(&events, name, version)
        .ok_or_else(|| unknown_version(name, version))
}
