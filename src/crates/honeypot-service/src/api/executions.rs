//! Executions: start, state, cancel, journal, artifacts, diff (spec §8).

use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use honeypot_config::model::{Effort, RepoConfig};
use honeypot_config::resolve::{ResolvedAgent, ResolvedStep};
use honeypot_config::{Catalog, ResolveError, ResolvedOrchestration};
use honeypot_core::projection::{
    ArtifactRecord, CheckpointRecord, ExecutionState, RewindRecord, StepRecord, WorkspaceRecord,
    WorktreeRecord,
};
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, LaunchEnd, ProjectId, RunOrigin, StepId,
    TaskEvent, TaskId,
};
use honeypot_engine::artifacts::{ArtifactScope, EXECUTION_DIFF};
use honeypot_engine::runs::StartPoint;
use honeypot_engine::scheduler::QueueReason;
use honeypot_engine::{EngineError, StartRequest, TaskSpec, WorkspaceMode};
use honeypot_git::Repo;
use honeypot_store::TaskLayout;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::inbox::{PendingView, pending_views};
use super::runs::{OriginView, started_by, task_spec};
use super::tasks::{ExecutionSummary, TaskPath, find_task};
use super::{ApiJson, ApiQuery, execution_id, preflight};
use crate::AppState;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

#[derive(Serialize)]
pub struct ExecutionView {
    id: ExecutionId,
    project: ProjectId,
    task: TaskId,
    orchestration: String,
    /// Status shown to the user (pending requests taken into account).
    status: ExecutionStatus,
    reason: Option<String>,
    /// Running in this service process (otherwise rebuilt from its journal).
    live: bool,
    steps: BTreeMap<StepId, StepRecord>,
    pending: Vec<PendingView>,
    artifacts: Vec<ArtifactRecord>,
    checkpoints: Vec<CheckpointRecord>,
    /// Work mode and repositories (branch, directory); `null` for journals written
    /// before this was recorded.
    workspace: Option<WorkspaceRecord>,
    /// Named worktrees its agents asked for, oldest first.
    worktrees: Vec<WorktreeRecord>,
    /// "Go back before step X" done so far, oldest first.
    rewinds: Vec<RewindRecord>,
    /// Steps running now, innermost last (live executions only): what "cancel the
    /// step" and "go back" act on.
    running_steps: Vec<StepId>,
    /// Agents of each step in the frozen configuration (journal step id), with the
    /// harness and model they run on: "who works on this step, with what".
    step_agents: BTreeMap<String, Vec<StepAgentView>>,
    /// Agents of this execution waiting for a slot, and why (live executions only).
    queue: Vec<QueuedView>,
    /// The agent that started this run (`start_run`); `null` for a run of the human.
    origin: Option<OriginView>,
    /// The runs its agents started, oldest first.
    runs: Vec<ExecutionSummary>,
    started_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct StepAgentView {
    name: String,
    harness: String,
    model: Option<String>,
    /// `step`, `supervisor` or `sub_agent` (one the supervisor may call).
    role: &'static str,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct QueuedView {
    step: Option<StepId>,
    /// `claude`, or `claude/work` for a named account.
    quota: String,
    /// `quota_paused`, `project_limit`, `harness_limit`, `total_limit` or `ready`.
    reason: &'static str,
    /// The limit that holds it, for the `*_limit` reasons.
    limit: Option<usize>,
}

fn agent_view(agent: &ResolvedAgent, role: &'static str) -> StepAgentView {
    StepAgentView {
        name: agent.name.clone(),
        harness: agent.harness.to_string(),
        model: agent.model.clone(),
        role,
    }
}

/// The agents of every step of a frozen configuration, by journal step id.
pub(crate) fn step_agents(config: &serde_json::Value) -> BTreeMap<String, Vec<StepAgentView>> {
    fn walk(prefix: &str, steps: &[ResolvedStep], out: &mut BTreeMap<String, Vec<StepAgentView>>) {
        for step in steps {
            let id = format!("{prefix}{}", step.id());
            match step {
                ResolvedStep::Agent(s) => {
                    out.insert(id, vec![agent_view(&s.agent, "step")]);
                }
                ResolvedStep::Supervised(s) => {
                    let mut agents = vec![agent_view(&s.supervisor, "supervisor")];
                    agents.extend(s.allowed_agents.iter().map(|a| agent_view(a, "sub_agent")));
                    out.insert(id, agents);
                }
                ResolvedStep::Loop(s) => walk(prefix, &s.steps, out),
                ResolvedStep::Orchestration(s) => walk(&format!("{id}."), &s.scope.steps, out),
                ResolvedStep::HumanGate(_) | ResolvedStep::Action(_) => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    if let Ok(resolved) = serde_json::from_value::<ResolvedOrchestration>(config.clone()) {
        walk("", &resolved.root.steps, &mut out);
    }
    out
}

/// The queued agents of execution `id`, with why they wait.
fn queue_of(core: &Core, id: &ExecutionId) -> Vec<QueuedView> {
    core.engine
        .scheduler()
        .queued()
        .into_iter()
        .filter(|q| q.request.execution.as_ref() == Some(id))
        .map(|q| {
            let (reason, limit) = match q.reason {
                QueueReason::QuotaPaused => ("quota_paused", None),
                QueueReason::TaskLimit { limit } => ("task_limit", Some(limit)),
                QueueReason::ProjectLimit { limit } => ("project_limit", Some(limit)),
                QueueReason::HarnessLimit { limit } => ("harness_limit", Some(limit)),
                QueueReason::TotalLimit { limit } => ("total_limit", Some(limit)),
                QueueReason::Ready => ("ready", None),
            };
            QueuedView {
                step: q.request.step,
                quota: q.request.quota.to_string(),
                reason,
                limit,
            }
        })
        .collect()
}

pub(crate) fn view(
    core: &Core,
    id: &ExecutionId,
    exec: &ExecRef,
    state: ExecutionState,
) -> ExecutionView {
    let board = core.board();
    let record = board.tasks.get(&exec.task);
    ExecutionView {
        origin: record
            .and_then(|r| r.execution(id)?.origin.as_ref())
            .map(OriginView::from),
        runs: record.map_or_else(Vec::new, |r| {
            started_by(r, id)
                .map(|(run, _)| ExecutionSummary::new(core, run))
                .collect()
        }),
        workspace: state.workspace.clone(),
        worktrees: state.worktrees.clone(),
        rewinds: state.rewinds.clone(),
        running_steps: core.engine.running_steps(id),
        step_agents: step_agents(&state.resolved_config),
        queue: queue_of(core, id),
        id: id.clone(),
        project: exec.project.clone(),
        task: exec.task.clone(),
        orchestration: exec.orchestration.clone(),
        status: state.status(),
        reason: state.status_reason.clone(),
        live: core.engine.live_executions().contains(id),
        pending: pending_views(&state, &exec.folder.run_artifacts(id)),
        steps: state.steps,
        artifacts: state.artifacts,
        checkpoints: state.checkpoints,
        started_at: state.started_at,
        updated_at: state.updated_at,
    }
}

pub(crate) fn lookup(core: &Core, id: &ExecutionId) -> ApiResult<(ExecRef, ExecutionState)> {
    let exec = core
        .exec_ref(id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    let state = core.exec_state(id).ok_or_else(|| {
        ApiError::not_found(
            "unknown_execution",
            format!("no journal for execution {id}"),
        )
    })?;
    Ok((exec, state))
}

#[derive(Deserialize)]
pub struct StartBody {
    #[serde(default)]
    points: Vec<u64>,
    orchestration: String,
    /// `worktree` (default) or `current_branch`.
    #[serde(default)]
    mode: Option<WorkspaceMode>,
    /// Repositories (names from `project.yaml`); absent = all of them.
    #[serde(default)]
    repos: Option<Vec<String>>,
    /// Another model and effort for this run, with `agent:<name>` only; absent = those of the
    /// agent.
    #[serde(default)]
    engine: Option<EngineBody>,
    /// End at this human review, as confirmed on the preview; absent = the whole recipe.
    #[serde(default)]
    end: Option<LaunchEnd>,
}

/// `null` is the default of the harness.
#[derive(Deserialize)]
struct EngineBody {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<Effort>,
}

impl EngineBody {
    fn apply(self, resolved: &mut ResolvedOrchestration) -> ApiResult<()> {
        if let Some(model) = &self.model
            && !honeypot_engine::is_model_name(model)
        {
            return Err(ApiError::invalid(
                "invalid_model",
                format!("{model:?} is not the name of a model"),
            ));
        }
        if resolved.set_single_agent_engine(self.model, self.effort) {
            Ok(())
        } else {
            Err(ApiError::invalid(
                "engine_of_recipe",
                "the agents of an orchestration keep their own model and effort",
            ))
        }
    }
}

impl StartBody {
    pub(crate) fn new(
        orchestration: String,
        mode: Option<WorkspaceMode>,
        repos: Option<Vec<String>>,
        end: Option<LaunchEnd>,
        points: Vec<u64>,
    ) -> Self {
        Self {
            points,
            orchestration,
            mode,
            repos,
            engine: None,
            end,
        }
    }
}

pub async fn start(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<StartBody>,
) -> ApiResult<(StatusCode, Json<ExecutionView>)> {
    let core = Arc::clone(&state.core);
    let project = path.run_project(path.find(&*path.board(&core)?)?)?;
    let task = path.task;
    let (id, exec, state_now) = launch(Arc::clone(&core), project, task, body).await?;
    Ok((
        StatusCode::CREATED,
        Json(view(&core, &id, &exec, state_now)),
    ))
}

/// Starts an execution of `task` (button or scheduled launch), beside those that already
/// work on it: each one has its own agents, and its own worktree in that mode. A planned launch of the
/// task is dropped: the task runs now.
pub(crate) async fn launch(
    core: Arc<Core>,
    project: ProjectId,
    task: TaskId,
    body: StartBody,
) -> ApiResult<(ExecutionId, ExecRef, ExecutionState)> {
    let runtime = core.task(&task)?;
    let _gate = runtime.gate.lock().await;
    let pstate = core.project_board(&project)?;
    let record = find_task(&pstate, &project, &task)?;
    if record.is_closed() {
        return Err(ApiError::conflict(
            "task_closed",
            "the task is closed: reopen it first",
        ));
    }
    if pstate.is_blocked(&task, |e| core.exec_status(e)) {
        return Err(ApiError::conflict(
            "task_blocked",
            "a dependency of the task is not done",
        ));
    }

    let catalog = core.catalog();
    let mut resolved = resolve(&catalog, &project, &body.orchestration)?;
    if let Some(engine) = body.engine {
        engine.apply(&mut resolved)?;
    }
    add_linked_repos(&catalog, &project, &record.projects, &mut resolved);
    let mode = body.mode.unwrap_or(WorkspaceMode::Worktree);
    let resolved = preflight::confirmed(
        &core,
        resolved,
        mode,
        body.repos.as_deref(),
        body.end.as_ref(),
    )
    .await?;
    let mut spec = task_spec(&task, record, None);
    if !body.points.is_empty() {
        super::points::append(record, &body.points, &mut spec.description)?;
    }
    let run = NewRun {
        project,
        orchestration: body.orchestration,
        folder: runtime.folder.clone(),
        spec,
        resolved,
        mode,
        repos: body.repos,
        start_from: Vec::new(),
        origin: None,
    };
    let started = start_locked(&core, run).await.map_err(|e| match e {
        EngineError::UnknownRepo(_) => ApiError::from(e),
        other => ApiError::invalid("start_failed", other.to_string()),
    })?;
    if !body.points.is_empty() {
        super::points::submitted(&core, &task, body.points, started.0.clone())?;
    }
    if pstate.scheduled.contains_key(&task) {
        let unscheduled = core.append_task(
            &task,
            TaskEvent::LaunchUnscheduled {
                reason: Some(format!("started as {}", started.0)),
            },
        );
        if let Err(e) = unscheduled {
            tracing::error!(task = %task, error = %e, "cannot journal the end of a planned launch");
        }
    }
    Ok(started)
}

/// The configuration a run is frozen with (§3): later edits of the YAML do not touch it.
pub(crate) fn resolve(
    catalog: &Catalog,
    project: &ProjectId,
    orchestration: &str,
) -> ApiResult<ResolvedOrchestration> {
    honeypot_config::resolve(catalog, project.as_str(), orchestration).map_err(|e| match &e {
        ResolveError::UnknownProject(_) => {
            ApiError::not_found("unknown_project", e.message_in("en"))
        }
        ResolveError::UnknownOrchestration { .. } => {
            ApiError::not_found("unknown_orchestration", e.message_in("en"))
        }
        ResolveError::InvalidCatalog(_) => {
            ApiError::invalid("invalid_orchestration", e.message_in("en"))
        }
    })
}

/// A run ready to start.
pub(crate) struct NewRun {
    /// The project whose configuration it runs with.
    pub project: ProjectId,
    pub orchestration: String,
    pub folder: TaskLayout,
    pub spec: TaskSpec,
    pub resolved: ResolvedOrchestration,
    pub mode: WorkspaceMode,
    pub repos: Option<Vec<String>>,
    pub start_from: Vec<StartPoint>,
    /// The agent that asked for it; `None` for the human.
    pub origin: Option<RunOrigin>,
}

/// Starts a run and journals it in its task, whose gate the caller holds.
pub(crate) async fn start_locked(
    core: &Core,
    run: NewRun,
) -> Result<(ExecutionId, ExecRef, ExecutionState), EngineError> {
    let task = run.spec.id.clone();
    let request = StartRequest {
        folder: run.folder.clone(),
        task: run.spec,
        resolved: run.resolved,
        mode: run.mode,
        repos: run.repos,
        start_from: run.start_from,
    };
    let engine = core.engine.clone();
    // Preparing worktrees runs git: off the async threads.
    let handle = tokio::task::spawn_blocking(move || engine.start(request))
        .await
        .map_err(|e| EngineError::Invalid(e.to_string()))??;

    let id = handle.id().clone();
    let exec = ExecRef {
        project: run.project.clone(),
        task: task.clone(),
        folder: run.folder,
        orchestration: run.orchestration.clone(),
    };
    core.register_execution(id.clone(), exec.clone());
    let created = core.append_task(
        &task,
        TaskEvent::ExecutionCreated {
            execution: id.clone(),
            project: run.project,
            orchestration: run.orchestration,
            origin: run.origin,
        },
    );
    if let Err(e) = created {
        tracing::error!(execution = %id, error = %e, "cannot journal the execution creation");
    }
    let state_now = handle.state();
    let waiter_id = id.clone();
    tokio::spawn(async move {
        let outcome = handle.wait().await;
        tracing::info!(execution = %waiter_id, status = ?outcome.status, "execution ended");
    });
    Ok((id, exec, state_now))
}

/// The scope of a task is every linked project: adds the repositories of the others to
/// those of the project it runs with. A name already taken is prefixed by its project.
pub(crate) fn add_linked_repos(
    catalog: &Catalog,
    main: &ProjectId,
    linked: &[ProjectId],
    resolved: &mut ResolvedOrchestration,
) {
    let repos = &mut resolved.project.repos;
    let before = repos.len();
    for project in linked.iter().filter(|p| *p != main) {
        let Some(entry) = catalog.projects.get(project.as_str()) else {
            continue;
        };
        for repo in &entry.config.value.repos {
            if repos.iter().any(|r| r.path == repo.path) {
                continue;
            }
            let mut repo = repo.clone();
            if repos.iter().any(|r| r.name == repo.name) {
                repo.name = format!("{project}-{}", repo.name);
            }
            repos.push(repo);
        }
    }
    if repos.len() != before {
        resolved.hash = resolved.compute_hash();
    }
}

pub async fn list_for_task(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<Vec<ExecutionSummary>>> {
    let core = &state.core;
    let pstate = path.board(core)?;
    let record = path.find(&pstate)?;
    Ok(Json(
        record
            .executions
            .iter()
            .map(|e| ExecutionSummary::new(core, e))
            .collect(),
    ))
}

pub async fn get(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<ExecutionView>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, st) = lookup(core, &id)?;
    Ok(Json(view(core, &id, &exec, st)))
}

/// `POST /executions/{e}/cancel`: the runs its agents started stop with it.
pub async fn cancel(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<ExecutionView>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, _) = lookup(core, &id)?;
    core.engine.cancel(&id).await.map_err(|e| match e {
        EngineError::UnknownExecution(_) => {
            ApiError::conflict("not_running", format!("execution {id} is not running"))
        }
        other => other.into(),
    })?;
    let (_, st) = lookup(core, &id)?;
    Ok(Json(view(core, &id, &exec, st)))
}

#[derive(Deserialize)]
pub struct EventsQuery {
    /// First `seq` to return (default 1).
    from: Option<u64>,
}

/// Durable events of the execution journal, from a sequence number (catch-up, rewind).
pub async fn events(
    State(state): State<AppState>,
    Path(execution): Path<String>,
    ApiQuery(q): ApiQuery<EventsQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, _) = lookup(core, &id)?;
    let path = exec.folder.run_events(&id);
    let events = honeypot_store::read_from::<ExecutionEvent>(path, q.from.unwrap_or(1))?;
    Ok(Json(
        serde_json::json!({ "execution": id, "events": events }),
    ))
}

#[derive(Serialize)]
pub struct ArtifactFile {
    name: String,
    size: u64,
}

fn collect_artifacts(dir: &FsPath, prefix: &str, out: &mut Vec<ArtifactFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue; // temporary files of atomic writes
        }
        let path = entry.path();
        if path.is_dir() {
            collect_artifacts(&path, &format!("{prefix}{name}/"), out);
        } else if let Ok(meta) = entry.metadata() {
            out.push(ArtifactFile {
                name: format!("{prefix}{name}"),
                size: meta.len(),
            });
        }
    }
}

pub async fn artifacts(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<Vec<ArtifactFile>>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, _) = lookup(core, &id)?;
    let mut files = Vec::new();
    collect_artifacts(&exec.folder.run_artifacts(&id), "", &mut files);
    // The diff is computed on demand, like for the agents.
    if !files.iter().any(|f| f.name == EXECUTION_DIFF) {
        files.push(ArtifactFile {
            name: EXECUTION_DIFF.to_owned(),
            size: 0,
        });
    }
    Ok(Json(files))
}

/// Raw content of an artifact (`review/findings` addresses a sub-orchestration scope).
pub async fn artifact(
    State(state): State<AppState>,
    Path((execution, name)): Path<(String, String)>,
) -> ApiResult<Response> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, st) = lookup(core, &id)?;
    let segments: Vec<&str> = name.split('/').collect();
    for segment in &segments {
        ArtifactScope::validate_name(segment)?;
    }
    let bytes = if name == EXECUTION_DIFF {
        diff_of(&id, &exec, &st).await?.into_bytes()
    } else {
        let mut path: PathBuf = exec.folder.run_artifacts(&id);
        path.extend(&segments);
        std::fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                ApiError::not_found("unknown_artifact", format!("no artifact {name}"))
            }
            _ => ApiError::internal(e),
        })?
    };
    let content_type = if std::str::from_utf8(&bytes).is_ok() {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    let mut response = bytes.into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    Ok(response)
}

/// Unified diff of the repositories of the execution against their first checkpoint.
pub async fn diff(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Response> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, st) = lookup(core, &id)?;
    let text = diff_of(&id, &exec, &st).await?;
    let mut response = text.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    Ok(response)
}

async fn diff_of(id: &ExecutionId, exec: &ExecRef, st: &ExecutionState) -> ApiResult<String> {
    let repos: Vec<RepoConfig> = st
        .resolved_config
        .get("project")
        .and_then(|p| p.get("repos"))
        .cloned()
        .and_then(|r| serde_json::from_value(r).ok())
        .unwrap_or_default();
    let mut bases: BTreeMap<String, String> = BTreeMap::new();
    for c in &st.checkpoints {
        bases
            .entry(c.repo.clone())
            .or_insert_with(|| c.git_ref.clone());
    }
    let worktrees = exec
        .folder
        .worktree(&honeypot_store::TaskLayout::run_worktree_name(id));

    tokio::task::spawn_blocking(move || {
        let mut selected: Vec<(String, PathBuf)> = Vec::new();
        for repo in &repos {
            let worktree = worktrees.join(&repo.name);
            if worktree.is_dir() {
                selected.push((repo.name.clone(), worktree));
            } else if bases.contains_key(&repo.name) {
                // Current-branch mode: only repositories that got a checkpoint were selected.
                selected.push((repo.name.clone(), PathBuf::from(&repo.path)));
            }
        }
        let mut out = String::new();
        for (name, workdir) in &selected {
            let git = Repo::open(workdir).map_err(ApiError::internal)?;
            let base = bases.get(name).map_or("HEAD", String::as_str);
            if git.head().map_err(ApiError::internal)?.is_none() && !bases.contains_key(name) {
                continue;
            }
            // Closing the task removes the checkpoints: nothing left to compare with.
            if bases.contains_key(name) && git.resolve(base).map_err(ApiError::internal)?.is_none()
            {
                return Err(ApiError::conflict(
                    "diff_gone",
                    "the checkpoints of this run were removed when its task was closed",
                ));
            }
            let diff = git.diff(base).map_err(ApiError::internal)?;
            if selected.len() > 1 {
                out.push_str(&format!("# repository: {name}\n"));
            }
            out.push_str(&diff);
        }
        Ok(out)
    })
    .await
    .map_err(ApiError::internal)?
}
