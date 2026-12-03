//! Planning of the `To do` column (spec §8): the order of its tasks (drag and drop) and
//! launches planned at a given time ("lancement programmé").

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_config::ResolveError;
use honeypot_core::{ProjectEvent, ProjectId, TaskId, WorkMode};
use honeypot_engine::WorkspaceMode;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::executions::{StartBody, launch};
use super::tasks::{TaskView, find_task, is_active, task_view};
use super::{ApiJson, project_id, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// How often the service looks for planned launches that are due.
const DUE_CHECK: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
pub struct TodoOrderBody {
    /// Tasks of the project, first = highest priority. Tasks left out go after them,
    /// by creation date.
    tasks: Vec<TaskId>,
}

#[derive(Serialize)]
pub struct TodoOrder {
    project: ProjectId,
    tasks: Vec<TaskId>,
}

/// Sets the order of the `To do` column of a project.
pub async fn set_todo_order(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<TodoOrderBody>,
) -> ApiResult<Json<TodoOrder>> {
    let core = &state.core;
    let project = project_id(project);
    let pstate = core.project_state(&project)?;
    for task in &body.tasks {
        find_task(&pstate, task)?;
    }
    core.append_project(&project, ProjectEvent::TodoReordered { order: body.tasks })?;
    let pstate = core.project_state(&project)?;
    Ok(Json(TodoOrder {
        project,
        tasks: pstate.todo_order,
    }))
}

pub async fn todo_order(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<TodoOrder>> {
    let project = project_id(project);
    let pstate = state.core.project_state(&project)?;
    Ok(Json(TodoOrder {
        project,
        tasks: pstate.todo_order,
    }))
}

#[derive(Deserialize)]
pub struct ScheduleBody {
    /// When to start (RFC 3339, e.g. `2026-12-02T08:00:00Z`). A time in the past starts
    /// at once.
    at: Timestamp,
    orchestration: String,
    /// `worktree` (default) or `current_branch`.
    #[serde(default)]
    mode: Option<WorkspaceMode>,
    /// Repositories (names from `project.yaml`); absent = all of them.
    #[serde(default)]
    repos: Option<Vec<String>>,
}

/// Plans the launch of a task (replaces a previous plan).
pub async fn schedule(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    ApiJson(body): ApiJson<ScheduleBody>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    if record.is_closed() {
        return Err(ApiError::conflict(
            "task_closed",
            "the task is closed: reopen it first",
        ));
    }
    let active = record
        .latest_execution()
        .and_then(|e| core.exec_status(&project, e))
        .is_some_and(is_active);
    if active {
        return Err(ApiError::conflict(
            "execution_active",
            "the task already has an execution in progress",
        ));
    }
    // Refuse at once what could never start; the configuration is frozen at launch.
    honeypot_config::resolve(&core.catalog(), project.as_str(), &body.orchestration).map_err(
        |e| match &e {
            ResolveError::UnknownProject(_) => {
                ApiError::not_found("unknown_project", e.message_in("en"))
            }
            ResolveError::UnknownOrchestration { .. } => {
                ApiError::not_found("unknown_orchestration", e.message_in("en"))
            }
            ResolveError::InvalidCatalog(_) => {
                ApiError::invalid("invalid_orchestration", e.message_in("en"))
            }
        },
    )?;
    let mode = match body.mode.unwrap_or(WorkspaceMode::Worktree) {
        WorkspaceMode::Worktree => WorkMode::Worktree,
        WorkspaceMode::CurrentBranch => WorkMode::CurrentBranch,
    };
    core.append_project(
        &project,
        ProjectEvent::LaunchScheduled {
            task: task.clone(),
            at: body.at,
            orchestration: body.orchestration,
            mode,
            repos: body.repos,
        },
    )?;
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}

/// Cancels the planned launch of a task (no-op when there is none).
pub async fn unschedule(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_state(&project)?;
    find_task(&pstate, &task)?;
    if pstate.scheduled.contains_key(&task) {
        core.append_project(
            &project,
            ProjectEvent::LaunchUnscheduled {
                task: task.clone(),
                reason: Some("cancelled by the human".to_owned()),
            },
        )?;
    }
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}

/// Starts the planned launches that are due, until the service stops.
pub(crate) async fn run_due_launches(core: Arc<Core>) {
    let mut stop = core.subscribe_shutdown();
    loop {
        launch_due(&core, Timestamp::now()).await;
        tokio::select! {
            _ = tokio::time::sleep(DUE_CHECK) => {}
            _ = stop.wait_for(|stopped| *stopped) => return,
        }
    }
}

/// One pass: every planned launch whose time has come starts. A task that waits for a
/// dependency or still runs stays planned; any other refusal drops the plan (journaled).
async fn launch_due(core: &Arc<Core>, now: Timestamp) {
    for project in core.project_ids() {
        let Ok(pstate) = core.project_state(&project) else {
            continue;
        };
        let due: Vec<_> = pstate
            .scheduled
            .iter()
            .filter(|(_, plan)| plan.at <= now)
            .map(|(task, plan)| (task.clone(), plan.clone()))
            .collect();
        for (task, plan) in due {
            let mode = match plan.mode {
                WorkMode::Worktree => WorkspaceMode::Worktree,
                WorkMode::CurrentBranch => WorkspaceMode::CurrentBranch,
            };
            let body = StartBody::new(plan.orchestration.clone(), Some(mode), plan.repos.clone());
            match launch(Arc::clone(core), project.clone(), task.clone(), body).await {
                Ok((id, _, _)) => {
                    tracing::info!(project = %project, task = %task, execution = %id, "planned launch started");
                }
                Err(e) if e.code == "task_blocked" || e.code == "execution_active" => {
                    tracing::debug!(task = %task, code = e.code, "planned launch waits");
                }
                Err(e) => {
                    tracing::warn!(task = %task, error = %e, "planned launch dropped");
                    let dropped = core.append_project(
                        &project,
                        ProjectEvent::LaunchUnscheduled {
                            task: task.clone(),
                            reason: Some(format!("cannot start: {}", e.message)),
                        },
                    );
                    if let Err(e) = dropped {
                        tracing::error!(task = %task, error = %e, "cannot journal a dropped launch");
                    }
                }
            }
        }
    }
}
