//! Runs started by agents: a supervisor starts a whole recipe inside its task (`start_run`).
//!
//! For the agent, the run it started is one more member of its team: it sleeps while the run
//! works, is woken up with its result, waits for it and stops it with the same tools. The run
//! has its own copy of the code, starting from the last commits of the agent, which merges the
//! branch afterwards.
//!
//! Only supervisors start runs. The human wrote the recipe, so its agents keep their own
//! permissions, whatever those of the agent that started it: a right too wide for any agent.
//!
//! The engine knows neither the recipes nor the other runs of the task: a [`RunHost`]
//! (the service) finds them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use honeypot_config::model::RepoConfig;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, ProjectId, Projection, RunOrigin,
    TaskId,
};
use honeypot_git::Repo;
use honeypot_store::TaskLayout;

use crate::artifacts::{SUMMARY_MD, is_reserved};
use crate::error::EngineError;
use crate::execution::Engine;
use crate::execution::ctx::{ExecutionCtx, Services};
use crate::execution::team::{Ending, Team};
use crate::sync::lock;
use crate::tools::{AgentId, SubAgentResult, ToolError};

/// Levels of runs below the one the human started.
pub const MAX_RUN_DEPTH: usize = 2;
/// Runs below the one the human started, at every level.
pub const MAX_RUNS: usize = 10;
const MAX_KEY: usize = 40;

/// A file copied into the artifacts of a run when it starts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunInput {
    pub name: String,
    pub path: PathBuf,
}

/// Where a new worktree starts: the last commit of `workdir`, for the repository `source`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPoint {
    pub source: PathBuf,
    pub workdir: PathBuf,
}

/// `start_run`, once the engine checked the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    pub task: TaskId,
    pub origin: RunOrigin,
    /// Absent: the project of the caller's run.
    pub project: Option<ProjectId>,
    /// Absent: the default one of the project.
    pub orchestration: Option<String>,
    /// Empty: every repository of the caller, or of the other project.
    pub repos: Vec<String>,
    pub inputs: Vec<RunInput>,
    pub start_from: Vec<StartPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunStarted {
    pub execution: ExecutionId,
    pub orchestration: String,
    /// The caller's run already had a run with this key: it is given back, whatever its state.
    pub existing: bool,
}

/// Finds the recipe, enforces the limits and starts the run.
#[async_trait]
pub trait RunHost: Send + Sync {
    /// A run with the same `origin.key` below the same run is given back when it works or
    /// succeeded, and resumed when it was interrupted. After a failure, a new one starts.
    async fn start_run(&self, request: RunRequest) -> Result<RunStarted, ToolError>;
}

/// The arguments of `start_run`.
#[derive(Debug, Clone, Default)]
pub(crate) struct RunSpec {
    pub key: String,
    pub prompt: String,
    pub title: Option<String>,
    pub orchestration: Option<String>,
    pub project: Option<String>,
    pub repos: Vec<String>,
    /// Artifacts of the caller.
    pub inputs: Vec<String>,
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Starts a run for `caller` and makes it a member of its team. The branch is the same in
/// every repository of the run.
pub(crate) async fn start(
    ctx: &Arc<ExecutionCtx>,
    caller: &AgentId,
    spec: RunSpec,
) -> Result<(RunStarted, String), ToolError> {
    let (team, workspace, scope) = ctx
        .with_agent(caller, |e| {
            (
                Arc::clone(&e.team),
                Arc::clone(&e.place.workspace),
                e.scope.clone(),
            )
        })
        .ok_or_else(|| ToolError::not_found(format!("agent {caller}")))?;
    if team.is_completed() {
        return Err(ToolError::refused("the step is already completed"));
    }
    let key = spec.key.trim().to_owned();
    let slug = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if key.is_empty() || key.len() > MAX_KEY || !key.chars().all(slug) {
        return Err(ToolError::invalid(format!(
            "`key` must be a short name: letters, digits, `-` and `_`, {MAX_KEY} characters at most"
        )));
    }
    if spec.prompt.trim().is_empty() {
        return Err(ToolError::invalid("the prompt is empty"));
    }
    let mut inputs = Vec::with_capacity(spec.inputs.len());
    for name in spec.inputs {
        crate::artifacts::ArtifactScope::validate_name(&name)?;
        if is_reserved(&name) {
            return Err(ToolError::invalid(format!(
                "{name} is provided by the engine to every run"
            )));
        }
        let path = scope.artifacts.path(&name);
        if !path.is_file() {
            return Err(ToolError::invalid(format!("no artifact {name:?} here")));
        }
        inputs.push(RunInput { name, path });
    }
    let host = ctx
        .services
        .run_host()
        .ok_or_else(|| ToolError::refused("this engine cannot start runs"))?;
    let started = host
        .start_run(RunRequest {
            task: ctx.task.id.clone(),
            origin: RunOrigin {
                execution: ctx.id.clone(),
                agent: caller.to_string(),
                title: non_empty(spec.title).unwrap_or_else(|| key.clone()),
                key: key.clone(),
                prompt: spec.prompt,
            },
            project: non_empty(spec.project).map(ProjectId::from),
            orchestration: non_empty(spec.orchestration),
            repos: spec.repos,
            inputs,
            start_from: workspace
                .repos()
                .iter()
                .map(|r| StartPoint {
                    source: r.source.clone(),
                    workdir: r.workdir.clone(),
                })
                .collect(),
        })
        .await?;

    let id = AgentId::from(started.execution.as_str());
    let run = Following {
        services: Arc::clone(&ctx.services),
        folder: ctx.folder.clone(),
        execution: started.execution.clone(),
        key,
        orchestration: started.orchestration.clone(),
        runtime: tokio::runtime::Handle::current(),
        // Already in the team: someone else follows it.
        ended: team.result(&id).is_some(),
    };
    let branch = run.branch();
    if run.ended {
        return Ok((started, branch));
    }
    // No agent is stopped between the check and the addition.
    let _guard = lock(&ctx.spawn_lock);
    if team.is_closed() {
        // Dropping `run` cancels it.
        return Err(ToolError::refused("this agent is over"));
    }
    team.add_run(&started.execution, |ending| {
        tokio::spawn(run.follow(ending, Arc::clone(&team))).abort_handle()
    });
    Ok((started, branch))
}

/// A run as its team sees it. Dropped before the end (the agent that started it is over, or
/// stopped it), it cancels the run.
struct Following {
    services: Arc<Services>,
    folder: TaskLayout,
    execution: ExecutionId,
    key: String,
    orchestration: String,
    runtime: tokio::runtime::Handle,
    ended: bool,
}

impl Drop for Following {
    fn drop(&mut self) {
        if self.ended || self.services.execution(&self.execution).is_none() {
            return;
        }
        let engine = Engine {
            services: Arc::clone(&self.services),
        };
        let execution = self.execution.clone();
        self.runtime.spawn(async move {
            if let Err(e) = engine.cancel(&execution).await {
                tracing::debug!(%execution, error = %e, "cancelling a run nobody follows");
            }
        });
    }
}

impl Following {
    fn branch(&self) -> String {
        let worktree = TaskLayout::run_worktree_name(&self.execution);
        Repo::task_branch(self.folder.name(), &worktree)
    }

    async fn follow(mut self, ending: Arc<Ending>, team: Arc<Team>) {
        if let Some(run) = self.services.execution(&self.execution) {
            // The sender lives in `run`.
            let _ = run.done.subscribe().wait_for(|done| *done).await;
        }
        self.ended = true;
        let id = AgentId::from(self.execution.as_str());
        let name = self.key.clone();
        let result = tokio::task::spawn_blocking(move || self.result())
            .await
            .unwrap_or_else(|e| SubAgentResult::failed(id, name, e.to_string()));
        if ending.claim() {
            ending.publish(result);
            team.has_news();
        }
    }

    /// What the run left on disk: its status, its `summary.md` and its branch.
    fn result(&self) -> SubAgentResult {
        let id = AgentId::from(self.execution.as_str());
        let failed = |reason: String| SubAgentResult::failed(id.clone(), self.key.clone(), reason);
        let path = self.folder.run_events(&self.execution);
        let state = match honeypot_store::read_from::<ExecutionEvent>(&path, 1) {
            Ok(events) => ExecutionState::replay(&events),
            Err(e) => return failed(e.to_string()),
        };
        if state.lifecycle != ExecutionStatus::Succeeded {
            let what = match state.lifecycle {
                ExecutionStatus::Cancelled => "was cancelled",
                ExecutionStatus::Interrupted => "was interrupted",
                _ => "failed",
            };
            let what = format!("the run `{}` {what}", self.key);
            return failed(match state.status_reason {
                Some(reason) => format!("{what}: {reason}"),
                None => what,
            });
        }
        let artifacts = self.folder.run_artifacts(&self.execution);
        let summary = std::fs::read_to_string(artifacts.join(SUMMARY_MD)).unwrap_or_default();
        let mut message = format!(
            "Run `{}` of the recipe `{}`.\n\n",
            self.key, self.orchestration
        );
        if !summary.trim().is_empty() {
            message.push_str(summary.trim());
            message.push_str("\n\n");
        }
        message.push_str(&format!("Artifacts of the run: {}", artifacts.display()));
        let repos = state.workspace.map(|w| w.repos).unwrap_or_default();
        if !repos.is_empty() {
            message.push_str(&format!("\nIts work is on the branch `{}`.", self.branch()));
        }
        for repo in repos {
            let dirty = Repo::open(&repo.workdir)
                .and_then(|git| git.has_uncommitted_changes())
                .unwrap_or(false);
            if dirty {
                message.push_str(&format!(
                    "\nChanges that are NOT committed remain in {} (repository {}): the branch \
                     does not have them.",
                    repo.workdir.display(),
                    repo.name
                ));
            }
        }
        SubAgentResult {
            hand_back: None,
            agent: id,
            name: self.key.clone(),
            succeeded: true,
            message: Some(message),
            error: None,
        }
    }
}

/// Commits to start from, by repository name: the last one of each start point. Work that is
/// not committed would silently be missing: it is refused.
pub(crate) fn bases(
    repos: &[RepoConfig],
    selected: Option<&[String]>,
    start_from: &[StartPoint],
) -> Result<BTreeMap<String, String>, EngineError> {
    let mut out = BTreeMap::new();
    for repo in repos {
        if selected.is_some_and(|s| !s.contains(&repo.name)) {
            continue;
        }
        let source = Path::new(&repo.path);
        let Some(point) = start_from.iter().find(|p| p.source == source) else {
            continue;
        };
        let git = Repo::open(&point.workdir)?;
        if git.has_uncommitted_changes()? {
            return Err(EngineError::UncommittedChanges(repo.name.clone()));
        }
        if let Some(head) = git.head()? {
            out.insert(repo.name.clone(), head);
        }
    }
    Ok(out)
}
