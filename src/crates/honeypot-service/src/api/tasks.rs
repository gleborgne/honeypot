//! Tasks, dependencies and the kanban (spec §8).

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::{ScheduledLaunch, TaskRecord};
use honeypot_core::{
    ExecutionId, ExecutionStatus, KanbanColumn, ProjectEvent, ProjectId, ProjectState, TaskId,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ApiJson, project_id, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Statuses in which an execution is still going (no new execution, no deletion).
pub fn is_active(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Queued
            | ExecutionStatus::Running
            | ExecutionStatus::Paused
            | ExecutionStatus::WaitingAnswer
            | ExecutionStatus::WaitingReview
            | ExecutionStatus::PausedQuota
    )
}

#[derive(Serialize)]
pub struct ExecutionSummary {
    id: ExecutionId,
    orchestration: String,
    status: Option<ExecutionStatus>,
    created_at: Timestamp,
}

#[derive(Serialize)]
pub struct TaskView {
    id: TaskId,
    project: ProjectId,
    title: String,
    description: String,
    success_criteria: Vec<String>,
    ticket_url: Option<String>,
    external_content: bool,
    depends_on: Vec<TaskId>,
    /// A dependency is not done: the task stays in `todo` with a blocked badge.
    blocked: bool,
    column: KanbanColumn,
    latest_execution: Option<ExecutionId>,
    /// Status of the latest execution.
    status: Option<ExecutionStatus>,
    created_at: Timestamp,
    updated_at: Timestamp,
    /// Place in the `To do` order chosen by the human (0 = first); `null` = after the
    /// ordered tasks, by creation date.
    todo_rank: Option<usize>,
    /// Launch planned for later (§8), if any.
    scheduled: Option<ScheduledLaunch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    executions: Option<Vec<ExecutionSummary>>,
}

pub fn task_view(
    core: &Core,
    project: &ProjectId,
    state: &ProjectState,
    id: &TaskId,
    record: &TaskRecord,
    detail: bool,
) -> TaskView {
    let status_of = |e: &ExecutionId| core.exec_status(project, e);
    let latest = record.latest_execution().cloned();
    let status = latest.as_ref().and_then(&status_of);
    TaskView {
        id: id.clone(),
        project: project.clone(),
        title: record.title.clone(),
        description: record.description.clone(),
        success_criteria: record.success_criteria.clone(),
        ticket_url: record.ticket_url.clone(),
        external_content: record.external_content,
        depends_on: record.depends_on.iter().cloned().collect(),
        blocked: state.is_blocked(id, status_of),
        column: KanbanColumn::from_execution(
            latest
                .as_ref()
                .map(|e| status_of(e).unwrap_or(ExecutionStatus::Queued)),
        ),
        latest_execution: latest,
        status,
        created_at: record.created_at,
        updated_at: record.updated_at,
        todo_rank: state.todo_rank(id),
        scheduled: state.scheduled.get(id).cloned(),
        executions: detail.then(|| {
            record
                .executions
                .iter()
                .map(|e| ExecutionSummary {
                    id: e.execution.clone(),
                    orchestration: e.orchestration.clone(),
                    status: core.exec_status(project, &e.execution),
                    created_at: e.created_at,
                })
                .collect()
        }),
    }
}

impl ExecutionSummary {
    pub fn new(
        core: &Core,
        project: &ProjectId,
        e: &honeypot_core::projection::ExecutionRef,
    ) -> Self {
        Self {
            id: e.execution.clone(),
            orchestration: e.orchestration.clone(),
            status: core.exec_status(project, &e.execution),
            created_at: e.created_at,
        }
    }
}

pub fn find_task<'a>(state: &'a ProjectState, id: &TaskId) -> ApiResult<&'a TaskRecord> {
    state
        .tasks
        .get(id)
        .ok_or_else(|| ApiError::not_found("unknown_task", format!("no task {id}")))
}

fn views_of(core: &Core, project: &ProjectId) -> ApiResult<Vec<TaskView>> {
    let state = core.project_state(project)?;
    let mut tasks: Vec<(&TaskId, &TaskRecord)> = state.tasks.iter().collect();
    tasks.sort_by_key(|(_, r)| r.created_at);
    Ok(tasks
        .into_iter()
        .map(|(id, record)| task_view(core, project, &state, id, record, false))
        .collect())
}

pub async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<Vec<TaskView>>> {
    Ok(Json(views_of(&state.core, &project_id(project))?))
}

#[derive(Deserialize)]
pub struct CreateTask {
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    success_criteria: Vec<String>,
    /// Link to a GitHub / Azure DevOps ticket, kept as is.
    #[serde(default)]
    ticket_url: Option<String>,
}

pub async fn create(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<CreateTask>,
) -> ApiResult<(StatusCode, Json<TaskView>)> {
    let core = &state.core;
    let project = project_id(project);
    if body.title.trim().is_empty() {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    let task = TaskId::new();
    core.append_project(
        &project,
        ProjectEvent::TaskCreated {
            task: task.clone(),
            title: body.title.trim().to_owned(),
            description: body.description,
            success_criteria: body.success_criteria,
            ticket_url: body.ticket_url.filter(|u| !u.trim().is_empty()),
            external_content: false,
        },
    )?;
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok((
        StatusCode::CREATED,
        Json(task_view(core, &project, &pstate, &task, record, true)),
    ))
}

pub async fn get(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}

#[derive(Deserialize)]
pub struct UpdateTask {
    title: Option<String>,
    description: Option<String>,
    success_criteria: Option<Vec<String>>,
}

pub async fn update(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    ApiJson(body): ApiJson<UpdateTask>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    find_task(&core.project_state(&project)?, &task)?;
    if body.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    core.append_project(
        &project,
        ProjectEvent::TaskUpdated {
            task: task.clone(),
            title: body.title.map(|t| t.trim().to_owned()),
            description: body.description,
            success_criteria: body.success_criteria,
        },
    )?;
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}

pub async fn remove(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    let busy = record
        .latest_execution()
        .and_then(|e| core.exec_status(&project, e))
        .is_some_and(is_active);
    if busy {
        return Err(ApiError::conflict(
            "execution_active",
            "the task has an execution in progress",
        ));
    }
    core.append_project(&project, ProjectEvent::TaskDeleted { task })?;
    Ok(StatusCode::NO_CONTENT)
}

/// "`task` waits for `dependency`". Refuses cycles.
pub async fn add_dependency(
    State(state): State<AppState>,
    Path((project, task, dependency)): Path<(String, String, String)>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task, dependency) = (project_id(project), task_id(task), task_id(dependency));
    let pstate = core.project_state(&project)?;
    find_task(&pstate, &task)?;
    find_task(&pstate, &dependency)?;
    if reaches(&pstate, &dependency, &task) {
        return Err(ApiError::invalid(
            "dependency_cycle",
            "this dependency would create a cycle",
        ));
    }
    core.append_project(
        &project,
        ProjectEvent::TaskDependencyAdded {
            task: task.clone(),
            depends_on: dependency,
        },
    )?;
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}

pub async fn remove_dependency(
    State(state): State<AppState>,
    Path((project, task, dependency)): Path<(String, String, String)>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task, dependency) = (project_id(project), task_id(task), task_id(dependency));
    find_task(&core.project_state(&project)?, &task)?;
    core.append_project(
        &project,
        ProjectEvent::TaskDependencyRemoved {
            task: task.clone(),
            depends_on: dependency,
        },
    )?;
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}

/// Does following `depends_on` links from `from` reach `target` (or is it `target`)?
fn reaches(state: &ProjectState, from: &TaskId, target: &TaskId) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from.clone()];
    while let Some(current) = stack.pop() {
        if &current == target {
            return true;
        }
        if !seen.insert(current.clone()) {
            continue;
        }
        if let Some(record) = state.tasks.get(&current) {
            stack.extend(record.depends_on.iter().cloned());
        }
    }
    false
}

const COLUMNS: [KanbanColumn; 9] = [
    KanbanColumn::Todo,
    KanbanColumn::InProgress,
    KanbanColumn::WaitingAnswer,
    KanbanColumn::ToReview,
    KanbanColumn::Done,
    KanbanColumn::Failed,
    KanbanColumn::Cancelled,
    KanbanColumn::PausedQuota,
    KanbanColumn::Interrupted,
];

#[derive(Serialize)]
pub struct Kanban {
    /// `null` for the global kanban.
    project: Option<ProjectId>,
    /// Every column, in display order, possibly empty.
    columns: Vec<KanbanColumnView>,
}

#[derive(Serialize)]
struct KanbanColumnView {
    column: KanbanColumn,
    tasks: Vec<TaskView>,
}

fn build_kanban(project: Option<ProjectId>, mut tasks: Vec<TaskView>) -> Kanban {
    // Ordered tasks first (the `To do` priorities), then by creation date.
    tasks.sort_by_key(|t| (t.todo_rank.is_none(), t.todo_rank, t.created_at));
    let mut columns: Vec<KanbanColumnView> = COLUMNS
        .iter()
        .map(|c| KanbanColumnView {
            column: *c,
            tasks: Vec::new(),
        })
        .collect();
    for task in tasks {
        if let Some(col) = columns.iter_mut().find(|c| c.column == task.column) {
            col.tasks.push(task);
        }
    }
    Kanban { project, columns }
}

pub async fn project_kanban(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<Kanban>> {
    let project = project_id(project);
    let tasks = views_of(&state.core, &project)?;
    Ok(Json(build_kanban(Some(project), tasks)))
}

pub async fn global_kanban(State(state): State<AppState>) -> ApiResult<Json<Kanban>> {
    let core = &state.core;
    let mut all = Vec::new();
    for project in core.project_ids() {
        all.extend(views_of(core, &project)?);
    }
    Ok(Json(build_kanban(None, all)))
}
