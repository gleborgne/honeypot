//! Complete deletion of a task: what would be lost is shown first, then, once the human
//! confirmed, everything the task owns goes: agents, worktrees, branches, checkpoints,
//! and its folder. Pushed branches and pull requests are never touched.
//!
//! Only these routes delete a task: no agent and no concierge tool leads here.

use std::path::Path as FsPath;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::{ExecutionId, ProjectId, TaskBoard, TaskEvent, TaskId};
use honeypot_engine::release::{
    ReleaseTarget, ReleasedResource, WorkAtRisk, purge_execution, retry_locked, work_at_risk,
};
use honeypot_store::TaskLayout;
use serde::{Deserialize, Serialize};

use super::tasks::{ExecutionSummary, find_task, is_active, release_target, unknown_task};
use super::{ApiQuery, project_id, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// What deleting a task would destroy.
#[derive(Serialize)]
pub struct DeletionPreview {
    /// To send back as `?confirm=`. It changes with the work at risk, so a confirmation
    /// only covers what the human saw.
    token: String,
    /// `false` when nothing would be lost: the deletion then needs no token.
    needs_confirmation: bool,
    /// Executions still going: they would be stopped.
    running: Vec<ExecutionSummary>,
    /// Uncommitted files and commits that exist nowhere else.
    at_risk: Vec<WorkAtRisk>,
    /// Pull requests opened by the task. They stay open.
    pull_requests: Vec<String>,
    /// Files attached to the task.
    files: usize,
}

/// What the deletion did.
#[derive(Serialize)]
pub struct DeletionReport {
    /// Worktrees, checkpoint refs and branches handled, one line each.
    resources: Vec<ReleasedResource>,
    /// The folder of the task when something in it could not be removed (a file open in
    /// another program). The service tries again at its next start.
    leftover: Option<String>,
}

#[derive(Deserialize)]
pub struct DeleteQuery {
    /// `token` of the preview the human accepted.
    confirm: Option<String>,
}

fn targets(core: &Core, executions: &[ExecutionId]) -> Vec<ReleaseTarget> {
    executions
        .iter()
        .filter_map(|e| release_target(core, e))
        .collect()
}

fn executions(core: &Core, task: &TaskId) -> ApiResult<Vec<ExecutionId>> {
    let record = core
        .task(task)?
        .state()
        .record
        .ok_or_else(|| unknown_task(task))?;
    Ok(record.executions.into_iter().map(|e| e.execution).collect())
}

async fn preview_of(core: &Arc<Core>, task: &TaskId) -> ApiResult<DeletionPreview> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let active: Vec<_> = record
        .executions
        .iter()
        .filter(|e| core.exec_status(&e.execution).is_some_and(is_active))
        .collect();
    let running: Vec<_> = active
        .iter()
        .map(|e| ExecutionSummary::new(core, e))
        .collect();
    let active_ids: Vec<_> = active.iter().map(|e| &e.execution).collect();
    let mut pull_requests: Vec<String> = record
        .executions
        .iter()
        .filter_map(|e| Some((&e.execution, core.exec_state(&e.execution)?)))
        .flat_map(|(id, st)| super::runs::pull_requests(core, id, &st))
        .collect();
    pull_requests.sort();
    pull_requests.dedup();
    let files = std::fs::read_dir(core.task(task)?.folder.files())
        .map_or(0, |entries| entries.flatten().count());

    let targets = targets(core, &executions(core, task)?);
    // Runs git: off the async threads.
    let at_risk: Vec<WorkAtRisk> =
        tokio::task::spawn_blocking(move || targets.iter().flat_map(work_at_risk).collect())
            .await
            .map_err(ApiError::internal)?;
    let seen = serde_json::to_string(&(&at_risk, active_ids)).map_err(ApiError::internal)?;
    Ok(DeletionPreview {
        token: honeypot_config::writer::content_hash(&seen),
        needs_confirmation: !running.is_empty() || !at_risk.is_empty(),
        running,
        at_risk,
        pull_requests,
        files,
    })
}

/// Refuses the deletion when `confirm` does not cover what would be lost now.
fn check(preview: &DeletionPreview, confirm: Option<&str>) -> ApiResult<()> {
    let covered = match confirm {
        Some(token) => token == preview.token,
        None => !preview.needs_confirmation,
    };
    if covered {
        return Ok(());
    }
    Err(ApiError::conflict(
        "deletion_unconfirmed",
        "deleting the task would lose work: confirm with the token of the preview",
    )
    .with(
        "preview",
        serde_json::to_value(preview).map_err(ApiError::internal)?,
    ))
}

async fn delete(
    core: &Arc<Core>,
    task: &TaskId,
    confirm: Option<&str>,
) -> ApiResult<DeletionReport> {
    let runtime = core.task(task)?;
    // No launch and no resume of this task until the end.
    let _gate = runtime.gate.lock().await;
    let accepted = preview_of(core, task).await?;
    check(&accepted, confirm)?;

    super::agent_review::stop_running(core, task).await?;
    let ids = executions(core, task)?;
    let live = core.engine.open_executions();
    let mut stopped = false;
    for id in ids.iter().filter(|id| live.contains(id)) {
        stopped = true;
        if let Err(e) = core.engine.cancel(id).await {
            tracing::warn!(execution = %id, error = %e, "stopping an execution before the deletion");
        }
    }
    if stopped {
        // The agents may have worked since the first look.
        let preview = preview_of(core, task).await?;
        // Stopping the accepted runs changes the token by design. Only their work
        // can change under the gate, so compare it directly with the accepted list.
        if !preview.at_risk.is_empty() && preview.at_risk != accepted.at_risk {
            check(&preview, confirm)?;
        }
    }
    core.append_task(task, TaskEvent::TaskDeleting)?;
    finish(core, task).await
}

/// Carries a confirmed deletion to its end. Safe to run again after a crash.
async fn finish(core: &Arc<Core>, task: &TaskId) -> ApiResult<DeletionReport> {
    let runtime = core.task(task)?;
    let folder = runtime.folder.clone();
    let targets = targets(core, &executions(core, task)?);
    let (resources, left) = tokio::task::spawn_blocking(move || {
        let resources: Vec<ReleasedResource> = targets.iter().flat_map(purge_execution).collect();
        let left = match remove_folder(&folder) {
            Ok(()) => None,
            Err(e) => {
                tracing::warn!(folder = %folder.dir().display(), error = %e, "the folder of a deleted task is still there");
                Some(folder.dir().display().to_string())
            }
        };
        (resources, left)
    })
    .await
    .map_err(ApiError::internal)?;
    for line in &resources {
        tracing::info!(task = %task, resource = ?line, "deleting a task");
    }
    core.drop_task(task);
    Ok(DeletionReport {
        resources,
        leftover: left,
    })
}

/// Removes the folder, its journal last: as long as the journal is there, the next start
/// of the service knows the deletion must be finished. `remove_dir_all` removes links and
/// junctions themselves, never what they point to.
fn remove_folder(folder: &TaskLayout) -> std::io::Result<()> {
    let journal = folder.events();
    let entries = match std::fs::read_dir(folder.dir()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for entry in entries {
        let path = entry?.path();
        if path != journal {
            retry_locked(|| remove(&path))?;
        }
    }
    retry_locked(|| remove(&journal))?;
    retry_locked(|| std::fs::remove_dir(folder.dir()))
}

fn remove(path: &FsPath) -> std::io::Result<()> {
    let kind = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?.file_type(),
    };
    if kind.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        // A link to a folder is removed as a folder on Windows, as a file elsewhere.
        std::fs::remove_file(path).or_else(|e| {
            if kind.is_symlink() {
                std::fs::remove_dir(path)
            } else {
                Err(e)
            }
        })
    }
}

/// At startup: finishes the deletions cut by a stop of the service.
pub async fn finish_deletions(core: Arc<Core>) {
    for task in core.deleting_tasks() {
        if let Err(e) = finish(&core, &task).await {
            tracing::error!(task = %task, error = %e, "cannot finish a deletion");
        }
    }
}

fn check_link(board: &TaskBoard, project: &ProjectId, task: &TaskId) -> ApiResult<()> {
    find_task(board, project, task).map(|_| ())
}

/// Logical bytes inside the task only. Never descend into links or Windows junctions.
fn folder_bytes(root: &FsPath) -> std::io::Result<u64> {
    let mut pending = vec![root.to_owned()];
    let mut total = 0u64;
    while let Some(path) = pending.pop() {
        let metadata = std::fs::symlink_metadata(&path)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
        }
        if metadata.is_file() {
            total = total.saturating_add(metadata.len());
        } else if metadata.is_dir() {
            for entry in std::fs::read_dir(path)? {
                pending.push(entry?.path());
            }
        }
    }
    Ok(total)
}

/// Measured only on request, off the async workers and outside the deletion gate.
pub async fn disk_usage(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<u64>> {
    let root = state.core.task(&task_id(task))?.folder.dir().to_owned();
    let bytes = tokio::task::spawn_blocking(move || folder_bytes(&root))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(bytes))
}

/// `GET /tasks/{t}/deletion`.
pub async fn preview(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<DeletionPreview>> {
    Ok(Json(preview_of(&state.core, &task_id(task)).await?))
}

/// `DELETE /tasks/{t}[?confirm=<token>]`.
pub async fn remove_task(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<DeleteQuery>,
) -> ApiResult<Json<DeletionReport>> {
    let report = delete(&state.core, &task_id(task), query.confirm.as_deref()).await?;
    Ok(Json(report))
}

/// `DELETE /projects/{p}/tasks/{t}[?confirm=<token>]`: the same, for a linked project.
pub async fn remove_project_task(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    ApiQuery(query): ApiQuery<DeleteQuery>,
) -> ApiResult<Json<DeletionReport>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    check_link(&*core.project_board(&project)?, &project, &task)?;
    Ok(Json(delete(core, &task, query.confirm.as_deref()).await?))
}
