//! The end of a task, and its reopening (spec §8).

use axum::Json;
use axum::extract::{Path, Query, State};
use honeypot_config::model::RepoConfig;
use honeypot_core::{ExecutionId, TaskEvent, TaskId, WorkMode};
use honeypot_engine::WorkspaceMode;
use honeypot_engine::release::{ReleaseRepo, ReleaseTarget, ReleasedResource, release_execution};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::{TaskPath, TaskView, is_active, view_of};
use crate::AppState;
use crate::api::ApiJson;
use crate::api::afterword::check_quiet;
use crate::api::review::decision::Decided;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Answer of `close`: the task, and what happened to each resource of its executions.
#[derive(Serialize)]
pub struct CloseReport {
    task: TaskView,
    /// Worktrees, checkpoint refs, branches and session directories handled, one line
    /// each (freed, kept with a reason, or failed with an error).
    resources: Vec<ReleasedResource>,
    /// What became of its points when a review was approved in the same call.
    #[serde(flatten)]
    pub(in crate::api) decided: Decided,
}

/// The points left were sent back: the task goes on.
pub(in crate::api) fn still_open(
    core: &Core,
    task: &TaskId,
    decided: Decided,
) -> ApiResult<CloseReport> {
    Ok(CloseReport {
        task: view_of(core, task)?,
        resources: Vec::new(),
        decided,
    })
}

#[derive(Deserialize, Default)]
pub struct HowToClose {
    /// What runs in the task stops first, and what waits for the human is dropped.
    #[serde(default)]
    stop: bool,
}

/// `POST /tasks/{t}/close` (§8): only when every execution of the task is
/// finished and nobody answers the human, unless `?stop=true` ends them first. Journals `TaskClosed`, then frees the resources of each execution, best
/// effort. Closing a closed task again retries the freeing.
pub async fn close(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Query(how): Query<HowToClose>,
) -> ApiResult<Json<CloseReport>> {
    let core = &state.core;
    let runtime = core.task(&path.task)?;
    // No launch, and no message to a finished agent, until the end.
    let _gate = runtime.gate.lock().await;
    if how.stop {
        let executions = path.find(&*path.board(core)?)?.executions.clone();
        let live = core.engine.open_executions();
        for run in executions.iter().map(|e| &e.execution) {
            if live.contains(run) || core.exec_status(run).is_some_and(is_active) {
                core.engine.cancel(run).await?;
            }
        }
    }
    let pstate = path.board(core)?;
    let record = path.find(&pstate)?;
    let task = path.task;
    let live = record
        .executions
        .iter()
        .any(|e| core.exec_status(&e.execution).is_some_and(is_active));
    if live {
        return Err(ApiError::conflict(
            "execution_active",
            "the task has an execution in progress",
        ));
    }
    check_quiet(core, &task, record)?;
    // The reviewer reads in the folders that go.
    crate::api::agent_review::stop_running(core, &task).await?;
    if !record.is_closed() {
        core.append_task(&task, TaskEvent::TaskClosed)?;
    }
    let targets: Vec<ReleaseTarget> = record
        .executions
        .iter()
        .filter_map(|e| release_target(core, &e.execution))
        .collect();
    let resources = tokio::task::spawn_blocking(move || {
        targets
            .iter()
            .flat_map(release_execution)
            .collect::<Vec<_>>()
    })
    .await
    .map_err(ApiError::internal)?;
    for line in &resources {
        tracing::info!(task = %task, resource = ?line, "closing a task");
    }
    Ok(Json(CloseReport {
        task: view_of(core, &task)?,
        resources,
        decided: Decided::default(),
    }))
}

/// What an execution may have left: the repositories of its frozen configuration
/// (only those it worked on, when known), its worktrees and session directories.
pub(in crate::api) fn release_target(
    core: &Core,
    execution: &ExecutionId,
) -> Option<ReleaseTarget> {
    let state = core.exec_state(execution);
    let mut repos: Vec<RepoConfig> = state
        .as_ref()
        .and_then(|st| st.resolved_config.get("project")?.get("repos").cloned())
        .and_then(|r| serde_json::from_value(r).ok())
        .unwrap_or_default();
    if let Some(workspace) = state.as_ref().and_then(|st| st.workspace.as_ref()) {
        repos.retain(|r| workspace.repos.iter().any(|w| w.name == r.name));
    }
    Some(ReleaseTarget {
        execution: execution.clone(),
        folder: core.exec_ref(execution)?.folder,
        mode: match state.as_ref().and_then(|st| st.workspace.as_ref()) {
            Some(workspace) if workspace.mode == WorkMode::CurrentBranch => {
                WorkspaceMode::CurrentBranch
            }
            _ => WorkspaceMode::Worktree,
        },
        worktrees: state
            .iter()
            .flat_map(|st| st.worktrees.iter().map(|w| w.name.clone()))
            .collect(),
        repos: repos
            .into_iter()
            .map(|r| ReleaseRepo {
                name: r.name,
                source: r.path.into(),
            })
            .collect(),
    })
}

/// `POST /tasks/{t}/reopen`: the task is back in the kanban. Worktrees
/// are not recreated: the next launch prepares a new workspace.
pub async fn reopen(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let closed = path.find(&*path.board(core)?)?.is_closed();
    let task = path.task;
    if closed {
        core.append_task(&task, TaskEvent::TaskReopened)?;
    }
    Ok(Json(view_of(core, &task)?))
}

/// Longest time a task is put aside for: a month.
const MAX_SNOOZE_HOURS: u32 = 31 * 24;

#[derive(Deserialize, Default)]
pub struct SnoozeBody {
    /// It comes back by itself after that. Absent: only when the human acts on it.
    #[serde(default)]
    hours: Option<u32>,
}

/// `POST /tasks/{t}/snooze`: the human puts the task aside for some hours, or until they act on
/// it again. Nothing stops in it. A closed task moves to the snoozed group.
pub async fn snooze(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<SnoozeBody>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    if let Some(hours) = body.hours
        && !(1..=MAX_SNOOZE_HOURS).contains(&hours)
    {
        return Err(ApiError::invalid(
            "invalid_snooze",
            format!("a task is put aside for 1 to {MAX_SNOOZE_HOURS} hours"),
        ));
    }
    let until = (body.hours).map(|h| Timestamp::now() + SignedDuration::from_hours(h.into()));
    if path.find(&*path.board(core)?)?.is_closed() {
        core.append_task(&path.task, TaskEvent::TaskReopened)?;
    }
    core.append_task(&path.task, TaskEvent::TaskSnoozed { until })?;
    Ok(Json(view_of(core, &path.task)?))
}

/// `POST /tasks/{t}/unsnooze`: the task is back among the others.
pub async fn unsnooze(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    path.find(&*path.board(core)?)?;
    core.wake_task(&path.task)?;
    Ok(Json(view_of(core, &path.task)?))
}

/// `POST /tasks/{t}/pin`: the task stays at hand, whatever its state.
pub async fn pin(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<TaskView>> {
    set_pinned(&state.core, &path, true)
}

pub async fn unpin(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<TaskView>> {
    set_pinned(&state.core, &path, false)
}

fn set_pinned(core: &Core, path: &TaskPath, on: bool) -> ApiResult<Json<TaskView>> {
    if path.find(&*path.board(core)?)?.pinned_at.is_some() != on {
        let event = match on {
            true => TaskEvent::TaskPinned,
            false => TaskEvent::TaskUnpinned,
        };
        core.append_task(&path.task, event)?;
    }
    Ok(Json(view_of(core, &path.task)?))
}
