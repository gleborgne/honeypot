//! Planning of the `To do` column (spec §8): the order of its tasks (drag and drop) and
//! launches planned at a given time ("lancement programmé").

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::{
    CodeStart, GlobalEvent, LaunchEnd, ProjectId, TaskBoard, TaskEvent, TaskId, WorkMode,
};
use honeypot_engine::WorkspaceMode;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::executions::{PLAN_GONE, StartBody, add_linked_repos, launch, resolve};
use super::tasks::{TaskPath, TaskView, find_task, unknown_task, view_of};
use super::{ApiJson, code, preflight, project_id};
use crate::AppState;
use crate::core::Core;
use crate::error::ApiResult;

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

/// `PUT /todo-order`: the order over every project.
pub async fn set_global_order(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<TodoOrderBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let board = core.board();
    if let Some(unknown) = body.tasks.iter().find(|t| !board.tasks.contains_key(*t)) {
        return Err(unknown_task(unknown));
    }
    core.append_global(GlobalEvent::TodoReordered { order: body.tasks })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets the order of the `To do` column of a project.
pub async fn set_todo_order(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<TodoOrderBody>,
) -> ApiResult<Json<TodoOrder>> {
    let core = &state.core;
    let project = project_id(project);
    let pstate = core.project_board(&project)?;
    for task in &body.tasks {
        find_task(&pstate, &project, task)?;
    }
    let order = merge_order(&pstate, &project, body.tasks);
    core.append_global(GlobalEvent::TodoReordered { order })?;
    Ok(Json(order_of(core, project)?))
}

pub async fn todo_order(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<TodoOrder>> {
    let project = project_id(project);
    Ok(Json(order_of(&state.core, project)?))
}

fn order_of(core: &Core, project: ProjectId) -> ApiResult<TodoOrder> {
    let board = core.project_board(&project)?;
    let tasks = board
        .todo_order
        .iter()
        .filter(|t| board.tasks[*t].projects.contains(&project))
        .cloned()
        .collect();
    Ok(TodoOrder { project, tasks })
}

/// The order is common to every project. The tasks of `project` take, in their new order,
/// the places they already held among the others; the rest goes at the end.
fn merge_order(board: &TaskBoard, project: &ProjectId, wanted: Vec<TaskId>) -> Vec<TaskId> {
    let mut wanted = wanted.into_iter();
    let mut order: Vec<TaskId> = board
        .todo_order
        .iter()
        .filter_map(|t| {
            if board.tasks[t].projects.contains(project) {
                wanted.next()
            } else {
                Some(t.clone())
            }
        })
        .collect();
    order.extend(wanted);
    order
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
    /// End at this human review, as confirmed on the preview; absent = the whole recipe.
    #[serde(default)]
    end: Option<LaunchEnd>,
    /// The points to add to the request.
    #[serde(default)]
    points: Vec<u64>,
    /// The commits to start from, as for a launch now.
    #[serde(default)]
    code: Vec<CodeStart>,
    /// As for a launch now: kept for the next launches of the project.
    #[serde(default)]
    agent_review: Option<bool>,
}

/// Plans the launch of a task (replaces a previous plan).
pub async fn schedule(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ScheduleBody>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let runtime = core.task(&path.task)?;
    let _gate = runtime.gate.lock().await;
    let pstate = path.board(core)?;
    let record = path.find(&pstate)?;
    let project = path.run_project(record)?;
    let task = path.task;
    let points = if body.points.is_empty() {
        Vec::new()
    } else {
        let points = super::points::chosen(core, record, &body.points)?;
        points.iter().map(|p| p.id).collect()
    };
    // Refuse at once what could never start; the configuration is frozen at launch.
    let catalog = core.catalog();
    let mut resolved = resolve(&catalog, &project, &body.orchestration)?;
    add_linked_repos(&catalog, &project, &record.projects, &mut resolved);
    let mode = body.mode.unwrap_or(WorkspaceMode::Worktree);
    let resolved = preflight::confirmed(
        core,
        resolved,
        mode,
        body.repos.as_deref(),
        body.end.as_ref(),
    )
    .await?;
    // Brought now: at the planned time the online repository may not answer.
    code::bring(core, &resolved, mode, body.repos.as_deref(), &body.code).await?;
    let mode = match mode {
        WorkspaceMode::Worktree => WorkMode::Worktree,
        WorkspaceMode::CurrentBranch => WorkMode::CurrentBranch,
    };
    core.append_task(
        &task,
        TaskEvent::LaunchScheduled {
            at: body.at,
            orchestration: body.orchestration,
            mode,
            repos: body.repos,
            end: body.end,
            points,
            code: body.code,
            agent_review: body.agent_review == Some(true),
        },
    )?;
    if record.is_closed() {
        core.append_task(&task, TaskEvent::TaskReopened)?;
    }
    if let Some(on) = body.agent_review {
        super::settings::remember_review(core, &project, on)?;
    }
    Ok(Json(view_of(core, &task)?))
}

/// Cancels the planned launch of a task (no-op when there is none).
pub async fn unschedule(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let pstate = path.board(core)?;
    path.find(&pstate)?;
    let task = path.task;
    if pstate.scheduled.contains_key(&task) {
        core.append_task(
            &task,
            TaskEvent::LaunchUnscheduled {
                reason: Some("cancelled by the user".to_owned()),
            },
        )?;
    }
    Ok(Json(view_of(core, &task)?))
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
/// dependency stays planned; any other refusal drops the plan (journaled).
async fn launch_due(core: &Arc<Core>, now: Timestamp) {
    let board = core.board();
    let due: Vec<_> = board
        .scheduled
        .iter()
        .filter(|(_, plan)| plan.at <= now)
        .filter_map(|(task, plan)| {
            let record = board.tasks.get(task)?;
            Some((record.main_project()?.clone(), task.clone(), plan.clone()))
        })
        .collect();
    {
        for (project, task, plan) in due {
            let mode = match plan.mode {
                WorkMode::Worktree => WorkspaceMode::Worktree,
                WorkMode::CurrentBranch => WorkspaceMode::CurrentBranch,
            };
            let mut body = StartBody::new(
                plan.orchestration.clone(),
                Some(mode),
                plan.repos.clone(),
                plan.end.clone(),
                plan.points.clone(),
                plan.code.clone(),
                plan.agent_review,
            );
            body.plan = Some(plan.clone());
            match launch(Arc::clone(core), project.clone(), task.clone(), body).await {
                Ok((id, _, _)) => {
                    tracing::info!(project = %project, task = %task, execution = %id, "planned launch started");
                }
                Err(e) if e.code == "task_blocked" => {
                    tracing::debug!(task = %task, code = e.code, "planned launch waits");
                }
                // Another plan may have taken its place while this one was tried.
                Err(e)
                    if e.code == PLAN_GONE || core.board().scheduled.get(&task) != Some(&plan) =>
                {
                    tracing::debug!(task = %task, code = e.code, "planned launch already over");
                }
                Err(e) => {
                    tracing::warn!(task = %task, error = %e, "planned launch dropped");
                    let dropped = core.append_task(
                        &task,
                        TaskEvent::LaunchUnscheduled {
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
