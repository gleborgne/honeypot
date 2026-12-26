//! What the human noted for themselves in the documents of a task.
//!
//! Only these routes read them. They are neither in the journal of the task nor in the notes of
//! its agents: no prompt, no tool and no concierge can get them.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use honeypot_core::private_note::MAX_PRIVATE_NOTES;
use honeypot_core::{PrivateNote, TaskId};

use super::task_id;
use crate::AppState;
use crate::core::{Core, Frame, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/private-notes", get(list))
        .route("/tasks/{task}/private-notes/{note}", delete(remove_one))
}

/// `GET /tasks/{t}/private-notes`, the last one first.
async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<PrivateNote>>> {
    let runtime = state.core.task(&task_id(task))?;
    let _guard = lock(&runtime.documents);
    let mut notes = read(&runtime)?;
    notes.reverse();
    Ok(Json(notes))
}

fn read(runtime: &TaskRuntime) -> ApiResult<Vec<PrivateNote>> {
    honeypot_store::private_notes(&runtime.folder).map_err(ApiError::internal)
}

/// `DELETE /tasks/{t}/private-notes/{note}`.
async fn remove_one(
    State(state): State<AppState>,
    Path((task, note)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    remove(&state.core, &task_id(task), &note)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) fn add(core: &Core, task: &TaskId, note: PrivateNote) -> ApiResult<()> {
    let runtime = core.task(task)?;
    {
        let _guard = lock(&runtime.documents);
        check_open(&runtime, task)?;
        if read(&runtime)?.len() >= MAX_PRIVATE_NOTES {
            return Err(ApiError::conflict(
                "too_many_notes",
                format!("{MAX_PRIVATE_NOTES} notes at most: remove some first"),
            ));
        }
        honeypot_store::add_private_note(&runtime.folder, note).map_err(ApiError::internal)?;
    }
    core.publish(Frame::PrivateNotesChanged { task: task.clone() });
    Ok(())
}

pub(super) fn remove(core: &Core, task: &TaskId, id: &str) -> ApiResult<()> {
    let runtime = core.task(task)?;
    {
        let _guard = lock(&runtime.documents);
        check_open(&runtime, task)?;
        let removed = honeypot_store::remove_private_note(&runtime.folder, id);
        if !removed.map_err(ApiError::internal)? {
            return Err(ApiError::not_found(
                "unknown_note",
                format!("no private note {id} in this task"),
            ));
        }
    }
    core.publish(Frame::PrivateNotesChanged { task: task.clone() });
    Ok(())
}

/// Its folder is leaving: a file written now would stay behind.
pub(super) fn check_open(runtime: &TaskRuntime, task: &TaskId) -> ApiResult<()> {
    match runtime.read(|state| state.deleting) {
        true => Err(super::unknown_task(task)),
        false => Ok(()),
    }
}
