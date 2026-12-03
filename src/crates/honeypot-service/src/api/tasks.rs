//! Tasks, dependencies and the kanban (spec §8).

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use honeypot_config::model::RepoConfig;
use honeypot_core::projection::{ScheduledLaunch, TaskRecord};
use honeypot_core::{
    ExecutionId, ExecutionStatus, KanbanColumn, ProjectEvent, ProjectId, ProjectState, TaskId,
};
use honeypot_engine::release::{ReleaseRepo, ReleaseTarget, ReleasedResource, release_execution};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::workstreams::{ParentLink, WorkstreamsBrief};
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
    /// Human name of the project (`project.yaml`); `null` when it left the root folder.
    project_name: Option<String>,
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
    /// When the task was closed (§8); `null` while it is open. A closed task is out of
    /// the kanban columns and of the default lists.
    closed_at: Option<Timestamp>,
    /// The parent task when this task is a workstream (§8); `found: false` when the
    /// parent is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<ParentLink>,
    /// How the workstreams of this task add up (most urgent family, counts); absent
    /// when it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    workstreams: Option<WorkstreamsBrief>,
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
    let workstreams = super::workstreams::brief(core, project, id);
    let mut column = KanbanColumn::from_execution(
        latest
            .as_ref()
            .map(|e| status_of(e).unwrap_or(ExecutionStatus::Queued)),
    );
    // The parent is done once its own run is done and its `now` workstreams are final.
    if column == KanbanColumn::Done && workstreams.as_ref().is_some_and(|w| w.open_now > 0) {
        column = KanbanColumn::InProgress;
    }
    TaskView {
        parent: record
            .parent
            .as_ref()
            .map(|p| super::workstreams::parent_link(core, p)),
        workstreams,
        id: id.clone(),
        project: project.clone(),
        project_name: core.project_name(project),
        title: record.title.clone(),
        description: record.description.clone(),
        success_criteria: record.success_criteria.clone(),
        ticket_url: record.ticket_url.clone(),
        external_content: record.external_content,
        depends_on: record.depends_on.iter().cloned().collect(),
        blocked: state.is_blocked(id, status_of),
        column,
        latest_execution: latest,
        status,
        created_at: record.created_at,
        updated_at: record.updated_at,
        todo_rank: state.todo_rank(id),
        scheduled: state.scheduled.get(id).cloned(),
        closed_at: record.closed_at,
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

/// Query of the task lists and kanbans: closed tasks are left out by default.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    include_closed: bool,
}

fn views_of(core: &Core, project: &ProjectId, include_closed: bool) -> ApiResult<Vec<TaskView>> {
    let state = core.project_state(project)?;
    let mut tasks: Vec<(&TaskId, &TaskRecord)> = state
        .tasks
        .iter()
        .filter(|(_, r)| include_closed || !r.is_closed())
        .collect();
    tasks.sort_by_key(|(_, r)| r.created_at);
    Ok(tasks
        .into_iter()
        .map(|(id, record)| task_view(core, project, &state, id, record, false))
        .collect())
}

/// `GET /projects/{p}/tasks[?include_closed=true]`.
pub async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Vec<TaskView>>> {
    Ok(Json(views_of(
        &state.core,
        &project_id(project),
        query.include_closed,
    )?))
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
            parent: None,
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
    core.append_project(&project, ProjectEvent::TaskDeleted { task: task.clone() })?;
    // The pasted images go with the task (best effort).
    if let Some(dir) = core.layout.task_attachments(&project, &task).parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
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
    /// Every column, in display order, possibly empty. Never holds a closed task.
    columns: Vec<KanbanColumnView>,
    /// Closed tasks, most recently closed first; only with `?include_closed=true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    closed: Option<Vec<TaskView>>,
}

#[derive(Serialize)]
struct KanbanColumnView {
    column: KanbanColumn,
    tasks: Vec<TaskView>,
}

fn build_kanban(project: Option<ProjectId>, tasks: Vec<TaskView>, include_closed: bool) -> Kanban {
    let (mut closed, mut tasks): (Vec<TaskView>, Vec<TaskView>) =
        tasks.into_iter().partition(|t| t.closed_at.is_some());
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
    closed.sort_by_key(|t| std::cmp::Reverse(t.closed_at));
    Kanban {
        project,
        columns,
        closed: include_closed.then_some(closed),
    }
}

/// `GET /projects/{p}/kanban[?include_closed=true]`.
pub async fn project_kanban(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Kanban>> {
    let project = project_id(project);
    let tasks = views_of(&state.core, &project, query.include_closed)?;
    Ok(Json(build_kanban(
        Some(project),
        tasks,
        query.include_closed,
    )))
}

/// `GET /kanban[?include_closed=true]`.
pub async fn global_kanban(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Kanban>> {
    let core = &state.core;
    let mut all = Vec::new();
    for project in core.project_ids() {
        all.extend(views_of(core, &project, query.include_closed)?);
    }
    Ok(Json(build_kanban(None, all, query.include_closed)))
}

/// Answer of `close`: the task, and what happened to each resource of its executions.
#[derive(Serialize)]
pub struct CloseReport {
    task: TaskView,
    /// Worktrees, checkpoint refs, branches and session directories handled, one line
    /// each (freed, kept with a reason, or failed with an error).
    resources: Vec<ReleasedResource>,
}

/// `POST /projects/{p}/tasks/{t}/close` (§8): only when every execution of the task is
/// finished. Journals `TaskClosed`, then frees the resources of each execution, best
/// effort. Closing a closed task again retries the freeing.
pub async fn close(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<CloseReport>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    let live = record.executions.iter().any(|e| {
        core.exec_status(&project, &e.execution)
            .is_some_and(is_active)
    });
    if live {
        return Err(ApiError::conflict(
            "execution_active",
            "the task has an execution in progress",
        ));
    }
    // A pending launch approval does not hold the parent back; a running workstream does.
    if super::workstreams::has_active_workstream(core, &project, &task) {
        return Err(ApiError::conflict(
            "workstream_active",
            "a workstream of the task has an execution in progress",
        ));
    }
    if !record.is_closed() {
        core.append_project(&project, ProjectEvent::TaskClosed { task: task.clone() })?;
    }
    let targets: Vec<ReleaseTarget> = record
        .executions
        .iter()
        .map(|e| release_target(core, &project, &e.execution))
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
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(CloseReport {
        task: task_view(core, &project, &pstate, &task, record, true),
        resources,
    }))
}

/// What an execution may have left: the repositories of its frozen configuration
/// (only those it worked on, when known), its worktrees and session directories.
fn release_target(core: &Core, project: &ProjectId, execution: &ExecutionId) -> ReleaseTarget {
    let state = core.exec_state(project, execution);
    let mut repos: Vec<RepoConfig> = state
        .as_ref()
        .and_then(|st| st.resolved_config.get("project")?.get("repos").cloned())
        .and_then(|r| serde_json::from_value(r).ok())
        .unwrap_or_default();
    if let Some(workspace) = state.as_ref().and_then(|st| st.workspace.as_ref()) {
        repos.retain(|r| workspace.repos.iter().any(|w| w.name == r.name));
    }
    ReleaseTarget {
        execution: execution.clone(),
        exec_dir: core.layout.execution_dir(project, execution),
        session_dir: core.layout.sessions_dir().join(execution.as_str()),
        repos: repos
            .into_iter()
            .map(|r| ReleaseRepo {
                name: r.name,
                source: r.path.into(),
            })
            .collect(),
    }
}

/// `POST /projects/{p}/tasks/{t}/reopen`: the task is back in the kanban. Worktrees
/// are not recreated: the next launch prepares a new workspace.
pub async fn reopen(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_state(&project)?;
    if find_task(&pstate, &task)?.is_closed() {
        core.append_project(&project, ProjectEvent::TaskReopened { task: task.clone() })?;
    }
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    Ok(Json(task_view(
        core, &project, &pstate, &task, record, true,
    )))
}
