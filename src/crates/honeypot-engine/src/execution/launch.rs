//! Launching an execution: what to launch, starting it, resuming it, its handle.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use honeypot_config::ResolvedOrchestration;
use honeypot_config::model::RepoConfig;
use honeypot_config::resolve::ResolvedStep;
use honeypot_core::projection::WorkspaceRecord;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, ProjectId, Projection, RequestId,
    StepId, StepState, WorkMode, WorkspaceRepo,
};
use honeypot_git::Repo;
use honeypot_store::TaskLayout;
use honeypot_trace::{Line, What};
use honeypot_workspace::lost::Traces;
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

use crate::artifacts::ArtifactScope;
use crate::error::EngineError;
use crate::journal::Journal;
use crate::runs::StartPoint;
use crate::sync::lock;
use crate::workspace::{Workspace, WorkspaceMode, WorktreeSet};

use super::ctx::ExecutionCtx;

use super::{Engine, TaskSpec};

/// Every event of an execution journal, from the start.
pub(super) fn journal_events(
    path: &std::path::Path,
) -> Result<Vec<honeypot_core::EventEnvelope<ExecutionEvent>>, EngineError> {
    Ok(honeypot_store::read_from::<ExecutionEvent>(path, 1)?)
}

/// Index of the first top-level step that did not succeed; `None`: they all did.
pub(super) fn first_unfinished(
    resolved: &ResolvedOrchestration,
    state: &ExecutionState,
) -> Option<usize> {
    resolved.root.steps.iter().position(|s| {
        !state
            .steps
            .get(&StepId::from(s.id()))
            .is_some_and(|r| matches!(r.state, StepState::Succeeded | StepState::Skipped))
    })
}

fn has_branch(repos: &[RepoConfig], repo: &WorkspaceRepo) -> bool {
    let source = repos.iter().find(|r| r.name == repo.name);
    let (Some(source), Some(branch)) = (source, &repo.branch) else {
        return false;
    };
    Repo::open(&source.path)
        .and_then(|git| git.resolve(&format!("refs/heads/{branch}")))
        .is_ok_and(|tip| tip.is_some())
}

/// What to launch.
#[derive(Debug, Clone)]
pub struct StartRequest {
    pub task: TaskSpec,
    /// Frozen configuration (journaled in `Started`).
    pub resolved: ResolvedOrchestration,
    pub mode: WorkspaceMode,
    /// Selected repositories (names from `project.yaml`); `None` = all of them.
    pub repos: Option<Vec<String>>,
    /// The folder of the task: the run, its worktrees and its sessions go in it.
    pub folder: TaskLayout,
    /// Worktree mode: where the repositories found here start, instead of their `HEAD`.
    pub start_from: Vec<StartPoint>,
    /// Worktree mode: the commit to start from, by name of repository. It must be there.
    pub commits: BTreeMap<String, String>,
}

/// How an execution ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionOutcome {
    pub status: ExecutionStatus,
    pub reason: Option<String>,
}

/// A started execution.
pub struct ExecutionHandle {
    id: ExecutionId,
    project: ProjectId,
    ctx: Arc<ExecutionCtx>,
    join: JoinHandle<ExecutionOutcome>,
}

impl std::fmt::Debug for ExecutionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecutionHandle")
            .field("id", &self.id)
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl ExecutionHandle {
    pub(super) fn new(
        id: ExecutionId,
        project: ProjectId,
        ctx: Arc<ExecutionCtx>,
        join: JoinHandle<ExecutionOutcome>,
    ) -> Self {
        Self {
            id,
            project,
            ctx,
            join,
        }
    }

    pub fn id(&self) -> &ExecutionId {
        &self.id
    }

    pub fn project(&self) -> &ProjectId {
        &self.project
    }

    /// State projected from the journal so far.
    pub fn state(&self) -> ExecutionState {
        self.ctx.journal.state()
    }

    /// Waits for the end of the execution (or its cancellation).
    pub async fn wait(self) -> ExecutionOutcome {
        self.finish().await.0
    }

    /// Waits for the end, and returns the final state the engine holds in memory.
    pub async fn finish(self) -> (ExecutionOutcome, ExecutionState) {
        let outcome = match self.join.await {
            Ok(outcome) => outcome,
            Err(_) => {
                let state = self.ctx.journal.state();
                ExecutionOutcome {
                    status: state.lifecycle,
                    reason: state.status_reason,
                }
            }
        };
        (outcome, self.ctx.journal.state())
    }
}

impl ExecutionCtx {
    /// The run, already in memory, begins. When its journal refuses it, it leaves the memory:
    /// nobody drives it.
    pub(super) fn begin(
        &self,
        mode: WorkMode,
        repos: Vec<WorkspaceRepo>,
    ) -> Result<(), EngineError> {
        let begun = self
            .append(ExecutionEvent::WorkspacePrepared { mode, repos })
            .and_then(|()| self.set_status(ExecutionStatus::Running, None));
        if begun.is_err() {
            self.driver_left();
        }
        begun
    }
}

impl Engine {
    /// Starts an execution: journals `Started` (with the frozen configuration),
    /// prepares the workspace (worktrees), writes `task.md`, then runs the steps
    /// on a tokio task. Must be called from a tokio runtime.
    pub fn start(&self, request: StartRequest) -> Result<ExecutionHandle, EngineError> {
        let StartRequest {
            task,
            resolved,
            mode,
            repos,
            folder,
            start_from,
            commits,
        } = request;
        // Refused before anything exists on disk.
        let mut bases = crate::runs::bases(&resolved.project.repos, repos.as_deref(), &start_from)?;
        bases.extend(commits);
        let id = ExecutionId::new();
        let project = ProjectId::from(resolved.project.key.clone());
        if let Some(max) = resolved.project.max_agents {
            self.services
                .scheduler
                .set_project_limit(project.clone(), Some(max as usize));
        }
        let run_dir = folder.run_dir(&id);
        std::fs::create_dir_all(&run_dir).map_err(|e| EngineError::io(&run_dir, e))?;
        let journal = Journal::open(
            &folder.run_events(&id),
            id.clone(),
            self.services.events.clone(),
        )?;
        journal.append(ExecutionEvent::Started {
            task: task.id.clone(),
            resolved_config: serde_json::to_value(&resolved)?,
        })?;

        let worktrees = TaskLayout::run_worktree_name(&id);
        let began = Instant::now();
        let prepared = Workspace::prepare(
            mode,
            &resolved.project.repos,
            repos.as_deref(),
            &WorktreeSet {
                dir: &folder.worktree(&worktrees),
                branch: &Repo::task_branch(folder.name(), &worktrees),
                bases,
            },
            &run_dir,
        )
        .map_err(EngineError::from)
        .and_then(|workspace| {
            let root = ArtifactScope::root(folder.run_artifacts(&id));
            let written = crate::artifacts::sync_task_attachments(&folder.files(), &root, &task)
                .and_then(|_| {
                    for input in &task.inputs {
                        let bytes = std::fs::read(&input.path)
                            .map_err(|e| EngineError::io(&input.path, e))?;
                        root.write(&input.name, &bytes)?;
                    }
                    Ok(())
                });
            match written {
                Ok(_) => Ok(workspace),
                Err(e) => {
                    workspace.discard();
                    Err(e)
                }
            }
        });
        self.services.tracer.write(|| {
            let failed = prepared.is_err();
            let line = Line::now(What::Prepared { failed }).took(began.elapsed());
            line.task(task.id.as_str()).run(id.as_str())
        });
        let workspace = match prepared {
            Ok(workspace) => workspace,
            Err(e) => {
                journal.append(ExecutionEvent::StatusChanged {
                    status: ExecutionStatus::Failed,
                    reason: Some(e.to_string()),
                })?;
                return Err(e);
            }
        };

        let ctx = Arc::new(ExecutionCtx::new(
            id.clone(),
            project.clone(),
            task,
            resolved,
            Arc::clone(&self.services),
            journal,
            workspace,
            folder,
        ));
        lock(&self.services.executions).insert(id.clone(), Arc::clone(&ctx));
        let mode = match mode {
            WorkspaceMode::Worktree => WorkMode::Worktree,
            WorkspaceMode::CurrentBranch => WorkMode::CurrentBranch,
        };
        let repos = ctx.workspace.repos().iter().map(|r| WorkspaceRepo {
            name: r.name.clone(),
            branch: r.branch.clone().or_else(|| {
                Repo::open(&r.source)
                    .ok()
                    .and_then(|g| g.current_branch().ok().flatten())
            }),
            workdir: r.workdir.clone(),
        });
        ctx.begin(mode, repos.collect())?;

        let driver = Arc::clone(&ctx);
        let join = tokio::spawn(async move { super::flow::drive(driver).await });
        *lock(&ctx.abort) = Some(join.abort_handle());
        Ok(ExecutionHandle {
            id,
            project,
            ctx,
            join,
        })
    }

    /// Whether an `Interrupted` execution was only waiting for the human at a top-level
    /// gate: resuming it asks again, and starts no agent.
    pub fn stopped_at_gate(state: &ExecutionState) -> bool {
        if state.lifecycle != ExecutionStatus::Interrupted {
            return false;
        }
        let Ok(resolved) =
            serde_json::from_value::<ResolvedOrchestration>(state.resolved_config.clone())
        else {
            return false;
        };
        first_unfinished(&resolved, state)
            .and_then(|at| resolved.root.steps.get(at))
            .is_some_and(|step| {
                matches!(step, ResolvedStep::HumanGate(_))
                    && state
                        .steps
                        .get(&StepId::from(step.id()))
                        .is_some_and(|r| r.state == StepState::WaitingHuman)
            })
    }

    /// Resumes an execution the service left `Interrupted` (a crash or a stop while it
    /// ran, §8). Its frozen configuration and workspace are reused; the requests nobody
    /// will answer are withdrawn and the run starts again at the first top-level step that
    /// did not succeed.
    ///
    /// When this step is one of agents and its first agent was at work, the step goes on in
    /// place: same agents, same sessions, same files (see `restart`). Otherwise the steps
    /// that were running fail ("interrupted"), and the checkpoint taken before the step is
    /// restored (unless other executions share the branch). Journals `Running`. Must be
    /// called from a tokio runtime.
    pub fn resume_interrupted(
        &self,
        project: &ProjectId,
        execution: &ExecutionId,
        folder: &TaskLayout,
        task: TaskSpec,
    ) -> Result<ExecutionHandle, EngineError> {
        self.restore_folders(execution, folder)?;
        let _guard = lock(&self.services.reopening);
        if let Some(ctx) = self.services.execution(execution) {
            return Err(if ctx.is_driven() {
                EngineError::NotInterrupted(execution.clone())
            } else {
                EngineError::Talking(execution.clone())
            });
        }
        let events = folder.run_events(execution);
        if !events.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let journal = Journal::open(&events, execution.clone(), self.services.events.clone())?;
        let state = journal.state();
        if state.lifecycle != ExecutionStatus::Interrupted {
            return Err(EngineError::NotInterrupted(execution.clone()));
        }
        let ctx = self.reopen(project, journal, execution, folder, task)?;
        let reason = crate::recovery::INTERRUPTED_REASON.to_owned();
        let start =
            first_unfinished(&ctx.resolved, &state).unwrap_or(ctx.resolved.root.steps.len());
        let past = journal_events(&events)?;
        let in_place = ctx
            .resolved
            .root
            .steps
            .get(start)
            .and_then(|step| super::restart::find(&past, step));
        // What an agent asked waits for the human as before: only its process is another one.
        let kept: Vec<&RequestId> = in_place.iter().flat_map(|i| i.kept_requests()).collect();
        let withdrawn: Vec<RequestId> = (state.pending.keys())
            .filter(|request| !kept.contains(request))
            .cloned()
            .collect();
        if !withdrawn.is_empty() {
            ctx.append(ExecutionEvent::RequestsWithdrawn {
                requests: withdrawn,
                reason: Some(reason.clone()),
            })?;
        }
        for (step, record) in &state.steps {
            if in_place.as_ref().is_some_and(|i| i.step == *step) {
                continue;
            }
            if matches!(
                record.state,
                StepState::Queued | StepState::Running | StepState::WaitingHuman
            ) {
                ctx.append(ExecutionEvent::StepStateChanged {
                    step: step.clone(),
                    state: StepState::Failed,
                    reason: Some(reason.clone()),
                })?;
            }
        }
        let ctx = Arc::new(ctx);
        if let Some(interrupted) = in_place {
            ctx.set_restart(interrupted);
        } else if let Some(step) = ctx.resolved.root.steps.get(start) {
            let step = StepId::from(step.id());
            let has_checkpoint = state.checkpoints.iter().any(|c| c.step == step);
            if has_checkpoint && !ctx.rollback_blocked() {
                ctx.restore(&step)?;
            }
        }
        lock(&self.services.executions).insert(execution.clone(), Arc::clone(&ctx));
        if let Err(e) = ctx.set_status(ExecutionStatus::Running, None) {
            ctx.driver_left();
            return Err(e);
        }
        ctx.watch_deadlines();
        let driver = Arc::clone(&ctx);
        let join = tokio::spawn(async move { super::flow::drive_from(driver, start).await });
        *lock(&ctx.abort) = Some(join.abort_handle());
        Ok(ExecutionHandle {
            id: execution.clone(),
            project: project.clone(),
            ctx,
            join,
        })
    }

    /// Creates again the worktrees of a run that closing its task removed, so that its agents
    /// can go on. It may run the `setup` command of the repositories: never call it under the
    /// `reopening` lock. The caller holds the gate of the task.
    pub(super) fn restore_folders(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
    ) -> Result<(), EngineError> {
        let path = folder.run_events(execution);
        if self.services.execution(execution).is_some() || !path.exists() {
            return Ok(());
        }
        let state = ExecutionState::replay(&journal_events(&path)?);
        let Some(record) = &state.workspace else {
            return Ok(());
        };
        let resolved: ResolvedOrchestration =
            serde_json::from_value(state.resolved_config.clone())?;
        let repos = &resolved.project.repos;
        let traces = |marks| Traces {
            execution: execution.as_str(),
            marks,
        };
        Workspace::restore_dirs(record, repos, traces(state.gates.marks())).map_err(|e| {
            EngineError::Invalid(format!("cannot create the folder of the agent again: {e}"))
        })?;
        for worktree in state.worktrees.iter().filter(|w| !w.integrated) {
            let mut record = WorkspaceRecord {
                mode: WorkMode::Worktree,
                repos: worktree.repos.iter().map(Into::into).collect(),
            };
            // Without its branch, its work was merged: its agent goes on in the run's folder.
            record.repos.retain(|repo| has_branch(repos, repo));
            if let Err(e) = Workspace::restore_dirs(&record, repos, traces(&[])) {
                tracing::warn!(worktree = %worktree.name, error = %e, "cannot create a worktree again");
            }
        }
        Ok(())
    }

    /// The run of `journal` in memory again, with its frozen configuration and its files.
    /// Nothing runs yet.
    pub(super) fn reopen(
        &self,
        project: &ProjectId,
        journal: Journal,
        execution: &ExecutionId,
        folder: &TaskLayout,
        task: TaskSpec,
    ) -> Result<ExecutionCtx, EngineError> {
        let state = journal.state();
        let resolved: ResolvedOrchestration =
            serde_json::from_value(state.resolved_config.clone())?;
        if let Some(max) = resolved.project.max_agents {
            self.services
                .scheduler
                .set_project_limit(project.clone(), Some(max as usize));
        }
        let record = state.workspace.clone().ok_or_else(|| {
            EngineError::Invalid("the execution never prepared its workspace".to_owned())
        })?;
        if record.repos.iter().any(|r| !r.workdir.is_dir()) {
            return Err(EngineError::WorkspaceGone);
        }
        let run_dir = folder.run_dir(execution);
        let workspace = Workspace::reopen(&record, &resolved.project.repos, &run_dir)?;
        let used = honeypot_core::projection::lanes(&journal_events(&folder.run_events(execution))?)
            .len() as u64;
        let ctx = ExecutionCtx::new(
            execution.clone(),
            project.clone(),
            task,
            resolved,
            Arc::clone(&self.services),
            journal,
            workspace,
            folder.clone(),
        );
        ctx.skip_agent_ids(used);
        ctx.reopen_worktrees(&state.worktrees);
        Ok(ctx)
    }
}
