//! Points that become a task of their own. They leave this one with its name, and the new task
//! says where they come from.

use std::path::Path as FsPath;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::TaskPoint;
use honeypot_core::{PointChange, PointChanged, PointPromise, TaskEvent, TaskFollows, TaskId};
use serde::{Deserialize, Serialize};

use super::carried::promise;
use super::commands::stopped;
use super::{can_leave, locked, state_of};
use crate::AppState;
use crate::api::ApiJson;
use crate::api::tasks::TaskPath;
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
        let first = known[0].item.title.clone();
        for id in &ids {
            // The messages change one after the other.
            let board = core.board();
            let now = board.tasks.get(task).unwrap_or(record);
            if let Some(point) = now.point(*id) {
                stopped(core, task, now, point)?;
            }
        }
        let title = body.title.map(|t| t.trim().to_owned());
        let title = title.filter(|t| !t.is_empty());
        let new = core.create_task(NewTask {
            title: title.unwrap_or(first),
            projects: record.own_projects.clone(),
            groups: record.groups.clone(),
            description: String::new(),
            success_criteria: Vec::new(),
            ticket_url: None,
        })?;
        // First: after a stop, it says which points were on their way.
        let follows = TaskFollows {
            task: task.clone(),
            points: ids,
        };
        core.append_task(&new, TaskEvent::TaskFollows(follows.clone()))?;
        carry(core, &new, &follows, |_| true)?;
        Ok(NewTaskOfPoints { task: new })
    });
    made.await.map(|made| (StatusCode::CREATED, Json(made)))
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
    let there = new.read(|state| {
        let record = state.record.as_ref();
        record.map_or(0, |r| r.points.len() + r.withdrawn.len())
    });
    for (index, &id) in follows.points.iter().enumerate() {
        let point = old.read(|state| state.record.as_ref()?.point(id).cloned());
        let Some(point) = point.filter(|p| p.moved_to.is_none() && takes(p)) else {
            continue;
        };
        // They were written in that order, before anybody could add another one.
        if index >= there {
            copy_pictures(&old.folder.files(), &new.folder.files(), &point.text)
                .map_err(ApiError::internal)?;
            let note = point.opinion().and_then(|o| o.note.as_deref());
            let text = match note {
                Some(note) => format!("{}\n\n{}", point.text.trim_end(), note.trim()),
                None => point.text.clone(),
            };
            let added = TaskEvent::PointAdded {
                text,
                review: point.review,
                replaces: None,
                place: point.place.clone().map(Box::new),
            };
            let added = core.append_task(to, added)?.seq;
            promise(core, to, vec![added], Some(PointPromise::NextBatch))?;
        }
        let change = PointChange::MovedTo { task: to.clone() };
        core.append_task(from, TaskEvent::PointChanged(PointChanged { id, change }))?;
    }
    Ok(())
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
