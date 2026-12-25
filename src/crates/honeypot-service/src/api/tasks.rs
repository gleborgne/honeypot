//! Tasks, dependencies and the kanban (spec §8).

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use honeypot_config::model::RepoConfig;
use honeypot_core::projection::{
    Coordination, ExecutionRef, ScheduledLaunch, TaskGlance, TaskRecord,
};
use honeypot_core::{
    ExecutionId, ExecutionStatus, GroupId, ItemCounts, KanbanColumn, PlanStatus, PlanStep,
    ProjectId, TaskBoard, TaskEvent, TaskId,
};
use honeypot_engine::release::{ReleaseRepo, ReleaseTarget, ReleasedResource, release_execution};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::afterword::check_quiet;
use super::review::decision::Decided;
use super::runs::{OriginView, StepsBrief, lone_agent_brief, steps_brief};
use super::task_activity::{Doing, WorktreeView, activity};
use super::task_glance::{glance, last_change};
use super::task_search::{DocumentName, branches, document_names};
use super::{ApiJson, project_id, task_id};
use crate::AppState;
use crate::core::{Core, NewTask};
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
    /// The project whose configuration it runs with.
    project: ProjectId,
    orchestration: String,
    status: Option<ExecutionStatus>,
    created_at: Timestamp,
    /// The agent that started it (`start_run`); absent for a run of the human.
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<OriginView>,
    /// How much its agents talked to each other; absent when the journal cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    coordination: Option<Coordination>,
}

#[derive(Serialize)]
pub struct TaskView {
    id: TaskId,
    /// The main project (the first linked one); `null` without a project.
    project: Option<ProjectId>,
    /// Every project it covers, the main one first: the default scope of the agents.
    projects: Vec<ProjectId>,
    /// The projects linked one by one; the others come from `groups`.
    own_projects: Vec<ProjectId>,
    /// The linked groups.
    groups: Vec<GroupId>,
    /// Their names, in the same order.
    group_names: Vec<String>,
    /// Human name of the main project (`project.yaml`); `null` when it left the root folder.
    project_name: Option<String>,
    title: String,
    points: Vec<honeypot_core::projection::PointView>,
    /// Its points come from another task.
    #[serde(skip_serializing_if = "Option::is_none")]
    follows: Option<honeypot_core::TaskFollows>,
    description: String,
    success_criteria: Vec<String>,
    ticket_url: Option<String>,
    external_content: bool,
    depends_on: Vec<TaskId>,
    /// A dependency is not done: the task stays in `todo` with a blocked badge.
    blocked: bool,
    column: KanbanColumn,
    /// The execution of the human that says where the task stands: one that waits for them,
    /// else one that works, else the latest.
    latest_execution: Option<ExecutionId>,
    /// Its status; the one of a run below it when that run waits for the human.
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
    documents: DocumentsBrief,
    document_names: Vec<DocumentName>,
    /// Every branch its runs worked on.
    branches: Vec<String>,
    /// How far the work is: the items of the plans, or else the steps of the running recipe,
    /// or else those of an agent that works alone.
    /// `null` when nothing says it.
    progress: Option<StepsBrief>,
    /// Agents at work, over all the runs; those waiting for an answer count.
    agents: usize,
    /// Worktrees the task still holds; the merged ones are gone.
    worktrees: usize,
    /// The same, one line for each repository.
    worktree_list: Vec<WorktreeView>,
    /// What an agent says it does now, the one in charge first; `null` when none says it.
    doing: Option<Doing>,
    /// The same and more, in facts: tests, files, points, last sentence.
    glance: TaskGlance,
    #[serde(skip_serializing_if = "Option::is_none")]
    executions: Option<Vec<ExecutionSummary>>,
}

#[derive(Default, Serialize)]
pub struct DocumentsBrief {
    count: usize,
    /// The items of all of them.
    items: ItemCounts,
}

fn progress(
    core: &Core,
    record: &TaskRecord,
    status: Option<ExecutionStatus>,
    items: Vec<PlanStep>,
) -> Option<StepsBrief> {
    if !items.is_empty() {
        let is = |status: PlanStatus| move |s: &&PlanStep| s.status == status;
        return Some(StepsBrief {
            done: items.iter().filter(is(PlanStatus::Completed)).count(),
            total: items.len(),
            current: (items.iter().find(is(PlanStatus::InProgress))).map(|s| s.title.clone()),
            steps: items,
        });
    }
    // Only a running recipe is worth reading its state for.
    status.filter(|s| is_active(*s))?;
    let state = core.exec_state(record.leading_execution(|e| core.exec_status(e))?.0)?;
    // One agent has no recipe: "step 1 of 2" would say nothing about its work. Its own steps do,
    // as long as it is alone.
    let recipe = state.resolved_config["root"]["name"].as_str();
    if recipe.and_then(honeypot_config::single_agent).is_some() {
        return lone_agent_brief(core, record);
    }
    let brief = steps_brief(&state);
    (brief.total > 0).then_some(brief)
}

/// Where the task stands: the items of its plans, else the steps of its running recipe,
/// else those of the agent that works alone.
pub(crate) fn task_progress(core: &Core, id: &TaskId, record: &TaskRecord) -> Option<StepsBrief> {
    let status = record.current_status(|e| core.exec_status(e));
    let items = core.task(id).ok()?.plan_steps();
    progress(core, record, status, items)
}

pub fn task_view(
    core: &Core,
    board: &TaskBoard,
    id: &TaskId,
    record: &TaskRecord,
    detail: bool,
) -> TaskView {
    let project = record.main_project();
    let status_of = |e: &ExecutionId| core.exec_status(e);
    let (leading, status) = record.leading_execution(status_of).unzip();
    let (count, items, plan) = core
        .task(id)
        .map(|t| {
            let (count, items) = t.documents_summary();
            (count, items, t.plan_steps())
        })
        .unwrap_or_default();
    let now = activity(core, record);
    let tree = core.tree();
    TaskView {
        id: id.clone(),
        project: project.cloned(),
        projects: record.projects.clone(),
        own_projects: record.own_projects.clone(),
        groups: record.groups.clone(),
        group_names: record
            .groups
            .iter()
            .map(|g| tree.name(g).unwrap_or(g.as_str()).to_owned())
            .collect(),
        project_name: project.and_then(|p| core.project_name(p)),
        title: record.title.clone(),
        points: super::points::views(core, record),
        follows: record.follows.clone(),
        description: record.description.clone(),
        success_criteria: record.success_criteria.clone(),
        ticket_url: record.ticket_url.clone(),
        external_content: record.external_content,
        depends_on: record.depends_on.iter().cloned().collect(),
        blocked: board.is_blocked(id, status_of),
        column: KanbanColumn::of_task(status, now.agents > 0),
        latest_execution: leading.cloned(),
        status,
        created_at: record.created_at,
        updated_at: last_change(core, record, leading),
        todo_rank: board.todo_rank(id),
        scheduled: board.scheduled.get(id).cloned(),
        closed_at: record.closed_at,
        documents: DocumentsBrief { count, items },
        document_names: core
            .task(id)
            .map(|t| document_names(&t))
            .unwrap_or_default(),
        branches: branches(core, record),
        progress: progress(core, record, status, plan),
        agents: now.agents,
        worktrees: now.worktrees,
        worktree_list: now.worktree_list,
        doing: now.doing,
        glance: glance(core, id, record, leading),
        executions: detail.then(|| {
            record
                .executions
                .iter()
                .map(|e| ExecutionSummary::new(core, e))
                .collect()
        }),
    }
}

impl ExecutionSummary {
    pub fn new(core: &Core, e: &ExecutionRef) -> Self {
        let state = core.exec_state(&e.execution);
        Self {
            id: e.execution.clone(),
            orchestration: e.orchestration.clone(),
            status: state.as_ref().map(|s| s.status()),
            coordination: state.map(|s| s.coordination),
            created_at: e.created_at,
            project: e.project.clone(),
            origin: e.origin.as_ref().map(OriginView::from),
        }
    }
}

/// `/tasks/{task}/…`, or `/projects/{project}/tasks/{task}/…`: the same task, which must then
/// be linked to that project.
#[derive(Debug, Deserialize)]
pub struct TaskPath {
    #[serde(default)]
    project: Option<ProjectId>,
    pub task: TaskId,
}

impl TaskPath {
    pub fn board(&self, core: &Core) -> ApiResult<Arc<TaskBoard>> {
        match &self.project {
            Some(project) => core.project_board(project),
            None => Ok(core.board()),
        }
    }

    pub fn find<'a>(&self, board: &'a TaskBoard) -> ApiResult<&'a TaskRecord> {
        match &self.project {
            Some(project) => find_task(board, project, &self.task),
            None => board
                .tasks
                .get(&self.task)
                .ok_or_else(|| unknown_task(&self.task)),
        }
    }

    /// The project a run of the task takes its configuration from: the one of the path, else
    /// the main one.
    pub fn run_project(&self, record: &TaskRecord) -> ApiResult<ProjectId> {
        self.project
            .as_ref()
            .or(record.main_project())
            .cloned()
            .ok_or_else(|| {
                ApiError::invalid(
                    "project_required",
                    "link a project to the task before starting it",
                )
            })
    }
}

/// The task `id`, which must be linked to `project`.
pub fn find_task<'a>(
    board: &'a TaskBoard,
    project: &ProjectId,
    id: &TaskId,
) -> ApiResult<&'a TaskRecord> {
    board
        .tasks
        .get(id)
        .filter(|r| r.projects.contains(project))
        .ok_or_else(|| unknown_task(id))
}

pub fn unknown_task(id: &TaskId) -> ApiError {
    ApiError::not_found("unknown_task", format!("no task {id}"))
}

/// The task `id` as the API shows it.
pub fn view_of(core: &Core, id: &TaskId) -> ApiResult<TaskView> {
    let board = core.board();
    let record = board.tasks.get(id).ok_or_else(|| unknown_task(id))?;
    Ok(task_view(core, &board, id, record, true))
}

/// Query of the task lists and kanbans: closed tasks are left out by default.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    include_closed: bool,
}

/// The tasks, oldest first; those of one project when `project` is given.
fn views_of(
    core: &Core,
    project: Option<&ProjectId>,
    include_closed: bool,
) -> ApiResult<Vec<TaskView>> {
    let board = match project {
        Some(project) => core.project_board(project)?,
        None => core.board(),
    };
    let mut tasks: Vec<(&TaskId, &TaskRecord)> = board
        .tasks
        .iter()
        .filter(|(_, r)| project.is_none_or(|p| r.projects.contains(p)))
        .filter(|(_, r)| include_closed || !r.is_closed())
        .collect();
    tasks.sort_by_key(|(_, r)| r.created_at);
    Ok(tasks
        .into_iter()
        .map(|(id, record)| task_view(core, &board, id, record, false))
        .collect())
}

/// `GET /tasks[?include_closed=true]`: the tasks of every project.
pub async fn list_all(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Vec<TaskView>>> {
    Ok(Json(views_of(&state.core, None, query.include_closed)?))
}

/// `GET /projects/{p}/tasks[?include_closed=true]`.
pub async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Vec<TaskView>>> {
    Ok(Json(views_of(
        &state.core,
        Some(&project_id(project)),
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
    create_in(&state.core, vec![project_id(project)], Vec::new(), body)
}

#[derive(Deserialize)]
pub struct CreateAnyTask {
    /// Linked projects, the main one first; may be empty.
    #[serde(default)]
    projects: Vec<ProjectId>,
    /// Linked groups; may be empty.
    #[serde(default)]
    groups: Vec<GroupId>,
    #[serde(flatten)]
    task: CreateTask,
}

/// `POST /tasks`.
pub async fn create_any(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CreateAnyTask>,
) -> ApiResult<(StatusCode, Json<TaskView>)> {
    create_in(&state.core, body.projects, body.groups, body.task)
}

fn create_in(
    core: &Core,
    projects: Vec<ProjectId>,
    groups: Vec<GroupId>,
    body: CreateTask,
) -> ApiResult<(StatusCode, Json<TaskView>)> {
    if body.title.trim().is_empty() {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    let task = core.create_task(NewTask {
        title: body.title.trim().to_owned(),
        projects,
        groups,
        description: body.description,
        success_criteria: body.success_criteria,
        ticket_url: body.ticket_url.filter(|u| !u.trim().is_empty()),
    })?;
    Ok((StatusCode::CREATED, Json(view_of(core, &task)?)))
}

pub async fn get(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let pstate = core.project_board(&project)?;
    find_task(&pstate, &project, &task)?;
    Ok(Json(view_of(core, &task)?))
}

/// `GET /tasks/{t}`.
pub async fn get_any(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<TaskView>> {
    Ok(Json(view_of(&state.core, &task_id(task))?))
}

#[derive(Deserialize)]
pub struct LinkedProjects {
    /// Every linked project, the main one first; may be empty.
    projects: Vec<ProjectId>,
    /// Every linked group.
    #[serde(default)]
    groups: Vec<GroupId>,
}

/// `PUT /tasks/{t}/projects`: replaces the linked projects and groups. A run keeps the
/// configuration it was started with.
pub async fn link_projects(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<LinkedProjects>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let task = task_id(task);
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    // A project that left the root folder may stay linked, not be added.
    for project in body
        .projects
        .iter()
        .filter(|p| !record.projects.contains(p))
    {
        core.project(project)?;
    }
    for group in &body.groups {
        core.check_group(group)?;
    }
    core.append_task(
        &task,
        TaskEvent::ProjectsLinked {
            projects: body.projects,
            groups: body.groups,
        },
    )?;
    Ok(Json(view_of(core, &task)?))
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
    find_task(&*core.project_board(&project)?, &project, &task)?;
    update_in(core, &task, body)
}

/// `PATCH /tasks/{t}`.
pub async fn update_any(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<UpdateTask>,
) -> ApiResult<Json<TaskView>> {
    update_in(&state.core, &task_id(task), body)
}

fn update_in(core: &Core, task: &TaskId, body: UpdateTask) -> ApiResult<Json<TaskView>> {
    if body.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    core.append_task(
        task,
        TaskEvent::TaskUpdated {
            title: body.title.map(|t| t.trim().to_owned()),
            description: body.description,
            success_criteria: body.success_criteria,
        },
    )?;
    Ok(Json(view_of(core, task)?))
}

#[derive(Deserialize)]
pub struct Dependency {
    dependency: TaskId,
}

/// "`task` waits for `dependency`", of any project. Refuses cycles.
pub async fn add_dependency(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Path(Dependency { dependency }): Path<Dependency>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    let pstate = path.board(core)?;
    path.find(&pstate)?;
    let task = path.task;
    if !pstate.tasks.contains_key(&dependency) {
        return Err(unknown_task(&dependency));
    }
    if reaches(&pstate, &dependency, &task) {
        return Err(ApiError::invalid(
            "dependency_cycle",
            "this dependency would create a cycle",
        ));
    }
    core.append_task(
        &task,
        TaskEvent::TaskDependencyAdded {
            depends_on: dependency,
        },
    )?;
    Ok(Json(view_of(core, &task)?))
}

pub async fn remove_dependency(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Path(Dependency { dependency }): Path<Dependency>,
) -> ApiResult<Json<TaskView>> {
    let core = &state.core;
    path.find(&*path.board(core)?)?;
    let task = path.task;
    core.append_task(
        &task,
        TaskEvent::TaskDependencyRemoved {
            depends_on: dependency,
        },
    )?;
    Ok(Json(view_of(core, &task)?))
}

/// Does following `depends_on` links from `from` reach `target` (or is it `target`)?
fn reaches(state: &TaskBoard, from: &TaskId, target: &TaskId) -> bool {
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
    let tasks = views_of(&state.core, Some(&project), query.include_closed)?;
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
    let all = views_of(&state.core, None, query.include_closed)?;
    Ok(Json(build_kanban(None, all, query.include_closed)))
}

/// Answer of `close`: the task, and what happened to each resource of its executions.
#[derive(Serialize)]
pub struct CloseReport {
    task: TaskView,
    /// Worktrees, checkpoint refs, branches and session directories handled, one line
    /// each (freed, kept with a reason, or failed with an error).
    resources: Vec<ReleasedResource>,
    /// What became of its points when a review was approved in the same call.
    #[serde(flatten)]
    pub(super) decided: Decided,
}

/// The points left were sent back: the task goes on.
pub(super) fn still_open(core: &Core, task: &TaskId, decided: Decided) -> ApiResult<CloseReport> {
    Ok(CloseReport {
        task: view_of(core, task)?,
        resources: Vec::new(),
        decided,
    })
}

/// `POST /tasks/{t}/close` (§8): only when every execution of the task is
/// finished and nobody answers the human. Journals `TaskClosed`, then frees the resources of each execution, best
/// effort. Closing a closed task again retries the freeing.
pub async fn close(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<CloseReport>> {
    let core = &state.core;
    let runtime = core.task(&path.task)?;
    // No launch, and no message to a finished agent, until the end.
    let _gate = runtime.gate.lock().await;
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
pub(super) fn release_target(core: &Core, execution: &ExecutionId) -> Option<ReleaseTarget> {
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
