//! Runs that agents start inside their task (spec §8, `start_run`), and where a run stands.
//!
//! The service is the [`RunHost`] of the engine: it knows the recipes, the projects linked to
//! the task and its other runs, so it enforces the limits and gives back the run a key already
//! has instead of starting it twice.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use async_trait::async_trait;
use axum::http::StatusCode;
use honeypot_core::projection::{ExecutionRef, ExecutionState, TaskRecord};
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, PlanStatus, PlanStep, ProjectId, RunOrigin,
    StepId, StepState, TaskId,
};
use honeypot_engine::artifacts::SUMMARY_MD;
use honeypot_engine::runs::{MAX_RUN_DEPTH, MAX_RUNS};
use honeypot_engine::tools::{ToolError, ToolErrorCode};
use honeypot_engine::{
    EngineError, RunHost, RunRequest, RunStarted, StartedRun, TaskSpec, WorkspaceMode,
};
use serde::Serialize;
use serde_json::json;

use super::control::resume_locked;
use super::executions::{NewRun, add_linked_repos, resolve, start_locked};
use super::preflight;
use super::tasks::is_active;
use crate::core::Core;
use crate::error::ApiError;

/// The agent that started a run, as the clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct OriginView {
    execution: ExecutionId,
    agent: String,
    key: String,
    title: String,
}

impl From<&RunOrigin> for OriginView {
    fn from(origin: &RunOrigin) -> Self {
        Self {
            execution: origin.execution.clone(),
            agent: origin.agent.clone(),
            key: origin.key.clone(),
            title: origin.title.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// The statement of a run
// ---------------------------------------------------------------------------

/// The task as the engine runs it: all of it, or the part an agent asked for.
pub(crate) fn task_spec(
    task: &TaskId,
    record: &TaskRecord,
    origin: Option<&RunOrigin>,
) -> TaskSpec {
    let mut spec = TaskSpec::new(record.title.clone())
        .with_description(record.description.clone())
        .with_criteria(record.success_criteria.clone());
    spec.id = task.clone();
    match origin {
        Some(origin) => spec.part(origin),
        None => spec,
    }
}

/// The statement of a run that goes on: the one it started with.
pub(crate) fn spec_of_run(task: &TaskId, record: &TaskRecord, run: &ExecutionId) -> TaskSpec {
    let run = record.execution(run);
    let spec = task_spec(task, record, run.and_then(|run| run.origin.as_ref()));
    match run.and_then(|run| run.chat.as_deref()) {
        Some(words) => spec.chat(words),
        None => spec,
    }
}

/// The runs the agents of `execution` had started, for when it is resumed after a restart.
pub(crate) fn started_runs(
    core: &Core,
    record: &TaskRecord,
    execution: &ExecutionId,
) -> Vec<StartedRun> {
    started_by(record, execution)
        .map(|(run, origin)| StartedRun {
            agent: origin.agent.clone(),
            run: json!({
                "key": origin.key,
                "title": origin.title,
                "orchestration": run.orchestration,
                "status": core.exec_status(&run.execution),
            }),
        })
        .collect()
}

/// The runs that the agents of `execution` started themselves, oldest first.
pub(crate) fn started_by<'a>(
    record: &'a TaskRecord,
    execution: &'a ExecutionId,
) -> impl Iterator<Item = (&'a ExecutionRef, &'a RunOrigin)> {
    record
        .executions
        .iter()
        .filter_map(|e| Some((e, e.origin.as_ref()?)))
        .filter(move |(_, origin)| &origin.execution == execution)
}

// ---------------------------------------------------------------------------
// Where a run stands
// ---------------------------------------------------------------------------

fn artifacts_dir(core: &Core, execution: &ExecutionId) -> Option<PathBuf> {
    Some(core.exec_ref(execution)?.folder.run_artifacts(execution))
}

/// `summary.md` of a run, once written.
pub(crate) fn summary_path(core: &Core, execution: &ExecutionId) -> Option<PathBuf> {
    artifacts_dir(core, execution)
        .map(|dir| dir.join(SUMMARY_MD))
        .filter(|path| path.is_file())
}

/// Steps of the root scope of a run: done, total, the one running now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct StepsBrief {
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
    /// All of them by name, when a plan or the agent gives them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PlanStep>,
}

pub(crate) fn steps_brief(state: &ExecutionState) -> StepsBrief {
    let mut brief = StepsBrief::default();
    let Some(steps) = state.resolved_config["root"]["steps"].as_array() else {
        return brief;
    };
    brief.total = steps.len();
    for step in steps {
        let Some(id) = step["id"].as_str() else {
            return StepsBrief::default();
        };
        let id = StepId::from(id.to_owned());
        match state.steps.get(&id).map(|s| s.state) {
            Some(StepState::Succeeded | StepState::Skipped) => brief.done += 1,
            Some(StepState::Running | StepState::WaitingHuman | StepState::Queued)
                if brief.current.is_none() =>
            {
                brief.current = Some(id.to_string());
            }
            _ => {}
        }
    }
    brief
}

/// The steps of the only agent of the run that leads the task; `None` when it had helpers, when another run
/// works too, or when it did not say how many steps it has.
pub(crate) fn lone_agent_brief(core: &Core, record: &TaskRecord) -> Option<StepsBrief> {
    let (leading, _) = record.leading_execution(|e| core.exec_status(e))?;
    let busy = |run: &ExecutionId| core.engine.agents(run).iter().any(|a| a.status.is_live());
    let mut others = record.executions.iter().map(|run| &run.execution);
    if others.any(|run| run != leading && busy(run)) {
        return None;
    }
    let mut agents = core.engine.agents(leading);
    let agent = agents.pop().filter(|_| agents.is_empty())?;
    let steps = agent.progress?;
    let total = steps.total.filter(|total| *total > 0)?;
    let done = match steps.steps.is_empty() {
        true if steps.finished => total,
        true => steps.current.saturating_sub(1).min(total),
        false => steps
            .steps
            .iter()
            .filter(|s| s.status == PlanStatus::Completed)
            .count() as u32,
    };
    Some(StepsBrief {
        done: done as usize,
        total: total as usize,
        current: steps
            .step
            .filter(|step| done < total && !step.trim().is_empty()),
        steps: steps.steps,
    })
}

/// Is `step` the last one of the recipe? A step inside a loop or a sub-recipe never is.
pub(super) fn is_last_step(state: &ExecutionState, step: &StepId) -> bool {
    state.resolved_config["root"]["steps"]
        .as_array()
        .and_then(|steps| steps.last())
        .and_then(|last| last["id"].as_str())
        == Some(step.as_str())
}

/// URLs of the pull requests a `create_pr` step wrote in its output artifacts.
pub(crate) fn pull_requests(core: &Core, exec: &ExecutionId, st: &ExecutionState) -> Vec<String> {
    fn outputs(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                if map.get("action").and_then(|a| a.as_str()) == Some("create_pr") {
                    match map.get("output") {
                        Some(serde_json::Value::String(s)) => out.push(s.clone()),
                        Some(serde_json::Value::Array(items)) => {
                            out.extend(items.iter().filter_map(|i| i.as_str().map(str::to_owned)))
                        }
                        _ => {}
                    }
                }
                map.values().for_each(|v| outputs(v, out));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| outputs(v, out)),
            _ => {}
        }
    }
    let mut names = Vec::new();
    outputs(&st.resolved_config, &mut names);
    let mut urls = Vec::new();
    let Some(dir) = artifacts_dir(core, exec) else {
        return urls;
    };
    for name in names {
        if let Ok(text) = std::fs::read_to_string(dir.join(&name)) {
            urls.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|l| l.starts_with("http://") || l.starts_with("https://"))
                    .map(str::to_owned),
            );
        }
    }
    urls.sort();
    urls.dedup();
    urls
}

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

struct Host {
    core: Weak<Core>,
}

/// Injects the host into the engine (at startup).
pub(crate) fn install(core: &Arc<Core>) {
    core.engine.set_run_host(Arc::new(Host {
        core: Arc::downgrade(core),
    }));
}

#[async_trait]
impl RunHost for Host {
    async fn start_run(&self, request: RunRequest) -> Result<RunStarted, ToolError> {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| ToolError::refused("the service is stopping"))?;
        // In its own task: a caller that hangs up must not leave a run nobody knows.
        tokio::spawn(async move { start_for_agent(&core, request).await })
            .await
            .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))?
    }
}

pub(super) fn api_to_tool(e: ApiError) -> ToolError {
    match e.status {
        StatusCode::NOT_FOUND => ToolError::not_found(e.message),
        StatusCode::CONFLICT => ToolError::refused(e.message),
        StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => ToolError::invalid(e.message),
        _ => ToolError::new(ToolErrorCode::Internal, e.message),
    }
}

/// How many runs are above `execution`, and the one the human started.
fn root_of(record: &TaskRecord, execution: &ExecutionId) -> (usize, ExecutionId) {
    let (mut depth, mut root) = (0, execution.clone());
    // Bounded: a damaged journal could hold a cycle.
    while depth <= record.executions.len()
        && let Some(origin) = record.execution(&root).and_then(|e| e.origin.as_ref())
    {
        root = origin.execution.clone();
        depth += 1;
    }
    (depth, root)
}

async fn start_for_agent(core: &Arc<Core>, request: RunRequest) -> Result<RunStarted, ToolError> {
    let RunRequest {
        task,
        origin,
        project,
        orchestration,
        repos,
        inputs,
        start_from,
    } = request;
    let runtime = core.task(&task).map_err(api_to_tool)?;
    let _gate = runtime.gate.lock().await;
    let caller = core
        .exec_ref(&origin.execution)
        .ok_or_else(|| ToolError::not_found(format!("execution {}", origin.execution)))?;
    // While this waited for the gate, the caller may have been cancelled.
    if runtime.state().deleting || !core.engine.live_executions().contains(&origin.execution) {
        return Err(ToolError::refused("the run of this agent is over"));
    }
    let board = core.board();
    let record = board
        .tasks
        .get(&task)
        .ok_or_else(|| ToolError::not_found(format!("task {task}")))?;

    if let Some(existing) = existing_run(core, record, &origin).await? {
        return Ok(existing);
    }

    let (depth, root) = root_of(record, &origin.execution);
    if depth >= MAX_RUN_DEPTH {
        return Err(ToolError::refused(format!(
            "runs cannot be nested deeper than {MAX_RUN_DEPTH} levels: do this part with your \
             own agents"
        )));
    }
    if record.runs_below(&root).len() >= MAX_RUNS {
        return Err(ToolError::refused(format!(
            "agents already started {MAX_RUNS} runs, the limit: do this part with your own agents"
        )));
    }

    let project = project.unwrap_or_else(|| caller.project.clone());
    let same_project = project == caller.project;
    if !same_project && !record.projects.contains(&project) {
        let linked: Vec<&str> = record.projects.iter().map(ProjectId::as_str).collect();
        return Err(ToolError::refused(format!(
            "the project {project} is not linked to this task (linked: {}): ask the user to \
             link it",
            linked.join(", ")
        )));
    }
    let catalog = core.catalog();
    let orchestration = match orchestration {
        Some(name) => name,
        None => catalog
            .projects
            .get(project.as_str())
            .and_then(|e| e.config.value.default_orchestration.clone())
            .ok_or_else(|| {
                let known: Vec<&str> = catalog.orchestrations.keys().map(String::as_str).collect();
                ToolError::invalid(format!(
                    "the project {project} has no default recipe: give `orchestration` (known: {})",
                    known.join(", ")
                ))
            })?,
    };
    let mut resolved = resolve(&catalog, &project, &orchestration).map_err(api_to_tool)?;
    let own_repos = resolved.project.repos.len();
    add_linked_repos(&catalog, &project, &record.projects, &mut resolved);
    let repos = if !repos.is_empty() {
        Some(repos)
    } else {
        // The repositories the caller works in, or those of the other project.
        let all = resolved.project.repos.iter().enumerate();
        let kept = all.filter(|(ix, repo)| {
            if same_project && !start_from.is_empty() {
                let source = Path::new(&repo.path);
                start_from.iter().any(|p| p.source == source)
            } else {
                *ix < own_repos
            }
        });
        Some(kept.map(|(_, repo)| repo.name.clone()).collect())
    };
    let mode = WorkspaceMode::Worktree;
    preflight::check(core, &resolved, mode, repos.as_deref())
        .await
        .map_err(api_to_tool)?;
    let mut spec = task_spec(&task, record, Some(&origin));
    spec.inputs = inputs;
    let run = NewRun {
        project,
        orchestration: orchestration.clone(),
        folder: runtime.folder.clone(),
        spec,
        resolved,
        mode,
        repos,
        start_from,
        commits: Default::default(),
        origin: Some(origin),
        chat: None,
    };
    let (execution, _, _) = start_locked(core, run).await.map_err(|e| match e {
        EngineError::UnknownRepo(_) => ToolError::from(e),
        other => ToolError::refused(other.to_string()),
    })?;
    Ok(RunStarted {
        execution,
        orchestration,
        existing: false,
    })
}

/// The run the caller already started with this key, when there is no need for a new one: it
/// works, it succeeded, or it was interrupted and goes on.
async fn existing_run(
    core: &Arc<Core>,
    record: &TaskRecord,
    origin: &RunOrigin,
) -> Result<Option<RunStarted>, ToolError> {
    let Some((run, _)) = started_by(record, &origin.execution)
        .filter(|(_, o)| o.key == origin.key)
        .last()
    else {
        return Ok(None);
    };
    match core.exec_status(&run.execution) {
        Some(ExecutionStatus::Interrupted) => {
            let exec = core
                .exec_ref(&run.execution)
                .ok_or_else(|| ToolError::not_found(format!("execution {}", run.execution)))?;
            resume_locked(core, &run.execution, &exec, record)
                .await
                .map_err(api_to_tool)?;
        }
        Some(ExecutionStatus::Succeeded) => {}
        Some(status) if is_active(status) => {}
        _ => return Ok(None),
    }
    Ok(Some(RunStarted {
        execution: run.execution.clone(),
        orchestration: run.orchestration.clone(),
        existing: true,
    }))
}

/// The end of a run ends those its agents started. The engine already stops the ones a team
/// follows; this catches a run whose caller left while it was starting.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) {
    if super::agent_review::on_execution_event(core, execution, event) {
        // A review is not work of the task: no batch, no note, no point.
        return;
    }
    crate::task_concierge::on_execution_event(core, execution, event);
    crate::file_count::on_execution_event(core, execution, event);
    crate::batches::on_execution_event(core, execution);
    super::documents::on_execution_event(core, execution, event);
    super::points::on_execution_event(core, execution, event);
    super::team::on_execution_event(core, execution, event);
    let over = matches!(
        event,
        ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Succeeded
                | ExecutionStatus::Failed
                | ExecutionStatus::Cancelled,
            ..
        }
    );
    if !over {
        return;
    }
    let Some(exec) = core.exec_ref(execution) else {
        return;
    };
    let (core, execution) = (Arc::clone(core), execution.clone());
    tokio::spawn(async move {
        let Ok(runtime) = core.task(&exec.task) else {
            return;
        };
        // A start in progress holds the gate: it is seen once finished.
        let _gate = runtime.gate.lock().await;
        let board = core.board();
        let Some(record) = board.tasks.get(&exec.task) else {
            return;
        };
        let live = core.engine.live_executions();
        for (run, _) in started_by(record, &execution) {
            if live.contains(&run.execution)
                && let Err(e) = core.engine.cancel(&run.execution).await
            {
                tracing::debug!(run = %run.execution, error = %e, "cancelling a run left alone");
            }
        }
    });
}

#[test]
fn progress_only_counts_root_steps() {
    let state = ExecutionState {
        resolved_config: serde_json::json!({"root":{"steps":[
            {"type":"loop","id":"repeat","steps":[{"id":"inner"}]},
            {"type":"human_gate","id":"approve"}
        ]}}),
        ..Default::default()
    };
    assert_eq!(steps_brief(&state).total, 2);
    assert!(is_last_step(&state, &StepId::from("approve".to_string())));
    assert!(!is_last_step(&state, &StepId::from("inner".to_string())));
    assert_eq!(steps_brief(&ExecutionState::default()).total, 0);
}
