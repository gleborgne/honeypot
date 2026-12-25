//! Points that become a task of their own. They leave this one with its name, and the new task
//! says where they come from.

use std::path::Path as FsPath;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::{TaskPoint, TaskRecord};
use honeypot_core::{PointChange, PointChanged, PointPromise, TaskEvent, TaskFollows, TaskId};
use serde::{Deserialize, Serialize};

use super::carried::promise;
use super::commands::stopped;
use super::{can_leave, locked, state_of};
use crate::AppState;
use crate::api::ApiJson;
use crate::api::tasks::{TaskPath, unknown_task};
use crate::core::{Core, NewTask};
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct ToTaskBody {
    ids: Vec<u64>,
    /// Absent: the first words of the first point.
    #[serde(default)]
    title: Option<String>,
}

#[derive(Serialize)]
pub struct NewTaskOfPoints {
    task: TaskId,
}

/// `POST …/points/to-task`. The new task gets the points themselves, with their place; they
/// leave with its first launch.
pub async fn to_task(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ToTaskBody>,
) -> ApiResult<(StatusCode, Json<NewTaskOfPoints>)> {
    let made = locked(&state, path, move |core, task, record| {
        let ids = record.point_ids(&body.ids);
        let known: Vec<&TaskPoint> = ids.iter().filter_map(|id| record.point(*id)).collect();
        if ids.is_empty() || ids.len() < body.ids.len() || known.len() < ids.len() {
            return Err(ApiError::invalid(
                "invalid_points",
                "invalid point selection",
            ));
        }
        let closed = |p: &&TaskPoint| state_of(core, p).is_closed();
        if known.iter().any(closed) {
            return Err(ApiError::conflict(
                "stale_points",
                "the selected points have changed",
            ));
        }
        let title = body.title.map(|t| t.trim().to_owned());
        let title = title.filter(|t| !t.is_empty());
        let task = follow_up(core, task, ids, title)?;
        Ok(NewTaskOfPoints { task })
    });
    made.await.map(|made| (StatusCode::CREATED, Json(made)))
}

/// Makes the task that takes the points `ids`, their first ids. Done again after a stop, it goes on
/// with the task it had made. The caller holds the gate of the task.
pub(in crate::api) fn follow_up(
    core: &Core,
    task: &TaskId,
    ids: Vec<u64>,
    title: Option<String>,
) -> ApiResult<TaskId> {
    let follows = TaskFollows {
        task: task.clone(),
        points: ids,
    };
    let known = core.board();
    let mut known = known.tasks.iter();
    let made = known.find(|(_, new)| new.follows.as_ref() == Some(&follows));
    if let Some((made, _)) = made {
        carry(core, made, &follows, |p| !state_of(core, p).is_closed())?;
        return Ok(made.clone());
    }
    let mut first = None;
    for id in &follows.points {
        // The messages change one after the other.
        let board = core.board();
        let now = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        if let Some(point) = now.point(*id).filter(|p| !state_of(core, p).is_closed()) {
            first.get_or_insert_with(|| point.item.title.clone());
            stopped(core, task, now, point)?;
        }
    }
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let new = core.create_task(NewTask {
        title: title.or(first).unwrap_or_else(|| record.title.clone()),
        projects: record.own_projects.clone(),
        groups: record.groups.clone(),
        description: String::new(),
        success_criteria: Vec::new(),
        ticket_url: None,
    })?;
    // First: after a stop, it says which points were on their way.
    core.append_task(&new, TaskEvent::TaskFollows(follows.clone()))?;
    carry(core, &new, &follows, |p| !state_of(core, p).is_closed())?;
    Ok(new)
}

/// Gives the points to the task that follows, one after the other: each one is written there,
/// then leaves this one. Those that did both are left alone, so that it can be done again.
fn carry(
    core: &Core,
    to: &TaskId,
    follows: &TaskFollows,
    takes: impl Fn(&TaskPoint) -> bool,
) -> ApiResult<()> {
    let from = &follows.task;
    let (old, new) = (core.task(from)?, core.task(to)?);
    for &id in &follows.points {
        let point = old.read(|state| state.record.as_ref()?.point(id).cloned());
        let Some(point) = point.filter(|p| p.moved_to.is_none() && takes(p)) else {
            continue;
        };
        let note = point.opinion().and_then(|o| o.note.as_deref());
        let text = match note {
            Some(note) => format!("{}\n\n{}", point.text.trim_end(), note.trim()),
            None => point.text.clone(),
        };
        let next = Some(PointPromise::NextBatch);
        match new.read(|state| arrived(state.record.as_ref()?, id, &text)) {
            None => {
                // The note of the human may show pictures too.
                copy_pictures(&old.folder.files(), &new.folder.files(), &text)
                    .map_err(ApiError::internal)?;
                let added = TaskEvent::PointAdded {
                    text,
                    review: point.review,
                    replaces: None,
                    place: point.place.clone().map(Box::new),
                    came_from: Some(id),
                    remark: None,
                };
                let added = core.append_task(to, added)?.seq;
                promise(core, to, vec![added], next)?;
            }
            // Written, and stopped before its promise.
            Some((copy, true)) => promise(core, to, vec![copy], next)?,
            Some((_, false)) => {}
        }
        let change = PointChange::MovedTo { task: to.clone() };
        core.append_task(from, TaskEvent::PointChanged(PointChanged { id, change }))?;
    }
    Ok(())
}

/// The point that took over the point `id`, and whether it still waits for its promise. A journal
/// of before says only its words.
fn arrived(record: &TaskRecord, id: u64, text: &str) -> Option<(u64, bool)> {
    let is = |p: &TaskPoint| match p.came_from {
        Some(from) => from == id,
        None => p.text == text,
    };
    if record.withdrawn.iter().any(|w| is(&w.point)) {
        return Some((id, false));
    }
    let copy = record.points.iter().find(|p| is(p))?;
    let waits = copy.is_waiting() && copy.promised != Some(PointPromise::NextBatch);
    Some((copy.id, waits))
}

/// The pictures the text shows, `attachments/<file>`.
fn copy_pictures(from: &FsPath, to: &FsPath, text: &str) -> std::io::Result<()> {
    if !text.contains("attachments/") || !from.is_dir() {
        return Ok(());
    }
    for file in std::fs::read_dir(from)? {
        let file = file?;
        let name = file.file_name();
        if text.contains(&format!("attachments/{}", name.to_string_lossy())) {
            std::fs::create_dir_all(to)?;
            std::fs::copy(file.path(), to.join(name))?;
        }
    }
    Ok(())
}

/// At service start: the points a stop left on their way to another task.
pub(super) fn finish_moves(core: &Core) {
    let deleting = core.deleting_tasks();
    let board = core.board();
    for (new, record) in &board.tasks {
        let Some(follows) = &record.follows else {
            continue;
        };
        let gone = !board.tasks.contains_key(&follows.task) || deleting.contains(&follows.task);
        if gone || deleting.contains(new) {
            continue;
        }
        if let Err(e) = carry(core, new, follows, |p| can_leave(core, p)) {
            tracing::error!(task = %new, error = %e.message, "cannot finish moving points");
        }
    }
}
