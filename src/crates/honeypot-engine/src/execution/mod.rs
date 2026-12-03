//! The execution runner: starts an execution from a frozen
//! [`ResolvedOrchestration`], drives its steps, journals every durable event and
//! answers the API calls of the UI (human answers, permissions, cancellation).

pub(crate) mod agent;
mod control;
pub(crate) mod ctx;
mod flow;
mod inbox;

use std::net::SocketAddr;
use std::sync::Arc;

use honeypot_config::ResolvedOrchestration;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, HarnessKind, HumanAnswer,
    PermissionDecision, ProjectId, RequestId, StepId, StepState, TaskId, TaskParent, WorkMode,
    WorkspaceRepo,
};
use honeypot_mcp::{McpServer, SessionRegistry};
use honeypot_store::DataLayout;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::actions::{GitHost, UnconfiguredGitHost};
use crate::artifacts::ArtifactScope;
use crate::error::EngineError;
use crate::events::{EVENT_CHANNEL_CAPACITY, EngineEvent};
use crate::journal::Journal;
use crate::mcp::McpLink;
use crate::registry::HarnessRegistry;
use crate::scheduler::{CheckLocks, QuotaKey, SchedulerHandle, SchedulerLimits};
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, EngineTools};
use crate::workspace::{Workspace, WorkspaceMode};

pub(crate) use agent::spawn_sub_agent;
use ctx::{ExecutionCtx, QuotaBoard, Services};

/// Every event of an execution journal, from the start.
fn journal_events(
    path: &std::path::Path,
) -> Result<Vec<honeypot_core::EventEnvelope<ExecutionEvent>>, EngineError> {
    Ok(honeypot_store::read_from::<ExecutionEvent>(path, 1)?)
}

/// Environment variables given to every agent session.
pub const ENV_EXECUTION: &str = "HONEYPOT_EXECUTION";
/// Id of the agent run (`dev-3`): with the execution, what a tool [`crate::tools::Caller`] is.
pub const ENV_AGENT_ID: &str = "HONEYPOT_AGENT_ID";
/// Name of the agent definition (`dev`).
pub const ENV_AGENT: &str = "HONEYPOT_AGENT";
/// Journal id of the step.
pub const ENV_STEP: &str = "HONEYPOT_STEP";
/// `step_agent`, `supervisor` or `sub_agent`.
pub const ENV_ROLE: &str = "HONEYPOT_ROLE";
/// URL of the internal MCP server (when the engine runs one). The session token
/// is in `HONEYPOT_MCP_TOKEN` ([`honeypot_mcp::TOKEN_ENV_VAR`]).
pub const ENV_MCP_URL: &str = "HONEYPOT_MCP_URL";

/// The task an execution works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSpec {
    pub id: TaskId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    /// Set when the task is a workstream of another task (§8): one level only, so its
    /// supervisors cannot delegate, and its agents may `report_progress` / `ask_parent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TaskParent>,
    /// Generated context of a workstream (parent task, parent branches and work
    /// directories, read-only), appended to `task.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Files copied into the execution's artifacts at start (a snapshot of the parent's
    /// artifacts for a workstream, `parent_feedback.md` for a relaunch).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<crate::workstreams::ParentInput>,
    /// Directories the agents may read but never write (a workstream's view of its
    /// parent's work directories).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_only_dirs: Vec<std::path::PathBuf>,
    /// Set when the execution is resumed after a restart of the service (§8, rule 10):
    /// the current `task_status` of its workstreams, given to the supervisors it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_notice: Option<String>,
}

impl TaskSpec {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: TaskId::new(),
            title: title.into(),
            description: String::new(),
            success_criteria: Vec::new(),
            parent: None,
            context: None,
            inputs: Vec::new(),
            read_only_dirs: Vec::new(),
            restart_notice: None,
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_criteria<I, S>(mut self, criteria: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.success_criteria = criteria.into_iter().map(Into::into).collect();
        self
    }

    /// Content of the `task.md` virtual artifact.
    pub fn to_markdown(&self) -> String {
        self.to_markdown_with(false)
    }

    /// Like [`Self::to_markdown`]; `with_attachments` adds the line telling the agent
    /// that the images of the description are files in the `attachments/` folder.
    pub fn to_markdown_with(&self, with_attachments: bool) -> String {
        let mut out = format!("# {}\n", self.title);
        if !self.description.trim().is_empty() {
            out.push('\n');
            out.push_str(self.description.trim_end());
            out.push('\n');
        }
        if with_attachments {
            out.push('\n');
            out.push_str(crate::artifacts::TASK_ATTACHMENTS_NOTE);
            out.push('\n');
        }
        if !self.success_criteria.is_empty() {
            out.push_str("\n## Success criteria\n\n");
            for c in &self.success_criteria {
                out.push_str(&format!("- {c}\n"));
            }
        }
        if let Some(context) = self.context.as_deref().filter(|c| !c.trim().is_empty()) {
            out.push_str("\n## Context\n\n");
            out.push_str(context.trim_end());
            out.push('\n');
        }
        out
    }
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

/// Everything the engine needs.
#[derive(Clone)]
pub struct EngineConfig {
    pub layout: DataLayout,
    pub harnesses: HarnessRegistry,
    pub scheduler: SchedulerHandle,
    pub git_host: Arc<dyn GitHost>,
    /// Address the internal MCP server binds (`127.0.0.1:0` for any free port).
    /// `None`: no server; harnesses then only reach the tools when bridged.
    pub mcp: Option<SocketAddr>,
}

impl std::fmt::Debug for EngineConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineConfig")
            .field("layout", &self.layout)
            .field("harnesses", &self.harnesses)
            .field("mcp", &self.mcp)
            .finish_non_exhaustive()
    }
}

impl EngineConfig {
    /// Default scheduler (no limit) and no git host.
    pub fn new(layout: DataLayout, harnesses: HarnessRegistry) -> Self {
        Self {
            layout,
            harnesses,
            scheduler: SchedulerHandle::new(SchedulerLimits::default()),
            git_host: Arc::new(UnconfiguredGitHost),
            mcp: None,
        }
    }

    /// Runs the internal MCP server on `addr` (loopback only, e.g.
    /// `127.0.0.1:0`): every agent session then gets a token, the server URL and
    /// the harness-specific MCP configuration.
    pub fn with_mcp(mut self, addr: SocketAddr) -> Self {
        self.mcp = Some(addr);
        self
    }

    pub fn with_scheduler(mut self, scheduler: SchedulerHandle) -> Self {
        self.scheduler = scheduler;
        self
    }

    pub fn with_git_host(mut self, git_host: Arc<dyn GitHost>) -> Self {
        self.git_host = git_host;
        self
    }
}

/// The orchestration engine. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    pub(crate) services: Arc<Services>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// Builds the engine.
    ///
    /// # Panics
    ///
    /// Only with [`EngineConfig::with_mcp`], when the MCP server cannot start
    /// (address in use, no tokio runtime): use [`Engine::try_new`] to handle it.
    pub fn new(config: EngineConfig) -> Self {
        match Self::try_new(config) {
            Ok(engine) => engine,
            Err(e) => panic!("cannot build the engine: {e}"),
        }
    }

    /// Builds the engine, starting the MCP server if configured. With a server,
    /// must be called from a tokio runtime.
    pub fn try_new(config: EngineConfig) -> Result<Self, EngineError> {
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let listener = match config.mcp {
            Some(addr) => {
                if tokio::runtime::Handle::try_current().is_err() {
                    return Err(EngineError::Invalid(
                        "the MCP server needs a tokio runtime".to_owned(),
                    ));
                }
                let listener = std::net::TcpListener::bind(addr)
                    .map_err(|e| EngineError::Invalid(format!("cannot bind {addr}: {e}")))?;
                let local = listener
                    .local_addr()
                    .map_err(|e| EngineError::Invalid(format!("MCP server address: {e}")))?;
                Some((listener, local))
            }
            None => None,
        };
        let mcp = listener.as_ref().map(|(_, local)| McpLink {
            registry: SessionRegistry::new(),
            url: format!("http://{local}{}", honeypot_mcp::server::MCP_PATH),
            handle: std::sync::Mutex::new(None),
        });
        let services = Arc::new(Services {
            layout: config.layout,
            harnesses: config.harnesses,
            scheduler: config.scheduler,
            check_locks: CheckLocks::new(),
            git_host: config.git_host,
            events,
            quota: QuotaBoard::default(),
            executions: std::sync::Mutex::new(Default::default()),
            mcp,
            chats: Default::default(),
            workstreams: std::sync::RwLock::new(None),
            concierge: std::sync::RwLock::new(None),
        });
        if let (Some((listener, _)), Some(link)) = (listener, services.mcp.as_ref()) {
            let handle = McpServer::start_on(
                link.registry.clone(),
                crate::mcp::engine_backend(&services),
                listener,
            )
            .map_err(|e| EngineError::Invalid(format!("cannot start the MCP server: {e}")))?;
            *lock(&link.handle) = Some(handle);
        }
        Ok(Self { services })
    }

    /// URL of the internal MCP server (`http://127.0.0.1:<port>/mcp`), if running.
    pub fn mcp_url(&self) -> Option<String> {
        self.services.mcp.as_ref().map(|m| m.url.clone())
    }

    /// Session tokens of the internal MCP server, if running: one per live agent
    /// session (registered when the session starts, revoked when it ends).
    pub fn mcp_sessions(&self) -> Option<SessionRegistry> {
        self.services.mcp.as_ref().map(|m| m.registry.clone())
    }

    /// Stops the internal MCP server (in-flight tool calls are cancelled).
    pub fn shutdown_mcp(&self) {
        if let Some(link) = &self.services.mcp
            && let Some(handle) = lock(&link.handle).take()
        {
            handle.shutdown();
        }
    }

    /// Live events of every execution: journaled events, streaming deltas,
    /// notifications, task proposals.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.services.events.subscribe()
    }

    /// Injects the host of workstreams (§8). Without one, the workstream tools are refused.
    pub fn set_workstream_host(&self, host: Arc<dyn crate::workstreams::WorkstreamHost>) {
        *self
            .services
            .workstreams
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(host);
    }

    /// Delivers `text` from `from` to the live agents of `execution` named `to` (every
    /// live agent when `None`); `supervisors_only` keeps supervisors. Returns how many
    /// agents got it (0 when the execution does not run here).
    pub fn deliver_note(
        &self,
        execution: &ExecutionId,
        to: Option<&str>,
        supervisors_only: bool,
        from: &str,
        text: &str,
    ) -> usize {
        self.services.execution(execution).map_or(0, |ctx| {
            ctx.deliver_external(
                to,
                |role| !supervisors_only || role == crate::tools::Role::Supervisor,
                from,
                text,
            )
            .len()
        })
    }

    /// Whether a supervisor named `agent` runs in `execution` (a workstream question can
    /// go to it).
    pub fn supervisor_running(&self, execution: &ExecutionId, agent: &str) -> bool {
        self.services.execution(execution).is_some_and(|ctx| {
            ctx.agents().iter().any(|a| {
                a.name == agent
                    && a.role == crate::tools::Role::Supervisor
                    && matches!(
                        a.status,
                        crate::tools::AgentStatus::Queued | crate::tools::AgentStatus::Running
                    )
            })
        })
    }

    /// Definition name of the agent that asked the pending request `request` of
    /// `execution` (`ask_human`, `ask_parent`), when it runs here.
    pub fn pending_agent(&self, execution: &ExecutionId, request: &RequestId) -> Option<String> {
        self.services
            .execution(execution)
            .and_then(|ctx| ctx.pending_agent_name(request))
    }

    /// The task spec of a running execution.
    pub fn task_of(&self, execution: &ExecutionId) -> Option<TaskSpec> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.task.clone())
    }

    /// The tools API, for the MCP server.
    pub fn tools(&self) -> EngineTools {
        EngineTools::new(Arc::clone(&self.services))
    }

    pub fn scheduler(&self) -> &SchedulerHandle {
        &self.services.scheduler
    }

    pub fn layout(&self) -> &DataLayout {
        &self.services.layout
    }

    /// Starts an execution: journals `Started` (with the frozen configuration),
    /// prepares the workspace (worktrees), writes `task.md`, then runs the steps
    /// on a tokio task. Must be called from a tokio runtime.
    pub fn start(&self, request: StartRequest) -> Result<ExecutionHandle, EngineError> {
        let StartRequest {
            task,
            resolved,
            mode,
            repos,
        } = request;
        let id = ExecutionId::new();
        let project = ProjectId::from(resolved.project.key.clone());
        if let Some(max) = resolved.project.max_agents {
            self.services
                .scheduler
                .set_project_limit(project.clone(), Some(max as usize));
        }
        let layout = &self.services.layout;
        let exec_dir = layout.execution_dir(&project, &id);
        std::fs::create_dir_all(&exec_dir).map_err(|e| EngineError::io(&exec_dir, e))?;
        let journal = Journal::open(
            &layout.execution_events(&project, &id),
            id.clone(),
            self.services.events.clone(),
        )?;
        journal.append(ExecutionEvent::Started {
            task: task.id.clone(),
            resolved_config: serde_json::to_value(&resolved)?,
        })?;

        let artifacts_dir = layout.execution_artifacts(&project, &id);
        let prepared = Workspace::prepare(
            mode,
            &resolved.project.repos,
            repos.as_deref(),
            &exec_dir,
            id.as_str(),
        )
        .and_then(|workspace| {
            let root = ArtifactScope::root(&artifacts_dir);
            let written = crate::artifacts::sync_task_attachments(
                &layout.task_attachments(&project, &task.id),
                &root,
                &task,
            )
            .and_then(|_| {
                for input in &task.inputs {
                    let bytes =
                        std::fs::read(&input.path).map_err(|e| EngineError::io(&input.path, e))?;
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
            exec_dir,
            artifacts_dir,
        ));
        lock(&self.services.executions).insert(id.clone(), Arc::clone(&ctx));
        ctx.append(ExecutionEvent::WorkspacePrepared {
            mode: match mode {
                WorkspaceMode::Worktree => WorkMode::Worktree,
                WorkspaceMode::CurrentBranch => WorkMode::CurrentBranch,
            },
            repos: ctx
                .workspace
                .repos()
                .iter()
                .map(|r| WorkspaceRepo {
                    name: r.name.clone(),
                    branch: r.branch.clone().or_else(|| {
                        honeypot_git::Repo::open(&r.source)
                            .ok()
                            .and_then(|g| g.current_branch().ok().flatten())
                    }),
                    workdir: r.workdir.clone(),
                })
                .collect(),
        })?;
        ctx.set_status(ExecutionStatus::Running, None)?;

        let driver = Arc::clone(&ctx);
        let join = tokio::spawn(async move { flow::drive(driver).await });
        *lock(&ctx.abort) = Some(join.abort_handle());
        Ok(ExecutionHandle {
            id,
            project,
            ctx,
            join,
        })
    }

    /// Resumes an execution the service left `Interrupted` (a crash or a stop while it
    /// ran, §8). Its frozen configuration and workspace are reused; the requests nobody
    /// will answer are withdrawn, the steps that were running fail ("interrupted"), and
    /// the run starts again at the first top-level step that did not succeed, after
    /// restoring the checkpoint taken before it (unless other executions share the
    /// branch). Journals `Running`. Must be called from a tokio runtime.
    pub fn resume_interrupted(
        &self,
        project: &ProjectId,
        execution: &ExecutionId,
        task: TaskSpec,
    ) -> Result<ExecutionHandle, EngineError> {
        if self.services.execution(execution).is_some() {
            return Err(EngineError::NotInterrupted(execution.clone()));
        }
        let layout = &self.services.layout;
        let events = layout.execution_events(project, execution);
        if !events.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let journal = Journal::open(&events, execution.clone(), self.services.events.clone())?;
        let state = journal.state();
        if state.lifecycle != ExecutionStatus::Interrupted {
            return Err(EngineError::NotInterrupted(execution.clone()));
        }
        let resolved: ResolvedOrchestration =
            serde_json::from_value(state.resolved_config.clone())?;
        if let Some(max) = resolved.project.max_agents {
            self.services
                .scheduler
                .set_project_limit(project.clone(), Some(max as usize));
        }
        let exec_dir = layout.execution_dir(project, execution);
        let record = state.workspace.clone().ok_or_else(|| {
            EngineError::Invalid("the execution never prepared its workspace".to_owned())
        })?;
        let workspace = Workspace::reopen(&record, &resolved.project.repos, &exec_dir)?;
        let artifacts_dir = layout.execution_artifacts(project, execution);

        let reason = crate::recovery::INTERRUPTED_REASON.to_owned();
        if !state.pending.is_empty() {
            journal.append(ExecutionEvent::RequestsWithdrawn {
                requests: state.pending.keys().cloned().collect(),
                reason: Some(reason.clone()),
            })?;
        }
        for (step, record) in &state.steps {
            if matches!(
                record.state,
                StepState::Queued | StepState::Running | StepState::WaitingHuman
            ) {
                journal.append(ExecutionEvent::StepStateChanged {
                    step: step.clone(),
                    state: StepState::Failed,
                    reason: Some(reason.clone()),
                })?;
            }
        }
        let start = resolved
            .root
            .steps
            .iter()
            .position(|s| {
                !state
                    .steps
                    .get(&StepId::from(s.id()))
                    .is_some_and(|r| matches!(r.state, StepState::Succeeded | StepState::Skipped))
            })
            .unwrap_or(resolved.root.steps.len());
        let used_agents = honeypot_core::projection::lanes(&journal_events(&events)?).len() as u64;

        let ctx = Arc::new(ExecutionCtx::new(
            execution.clone(),
            project.clone(),
            task,
            resolved,
            Arc::clone(&self.services),
            journal,
            workspace,
            exec_dir,
            artifacts_dir,
        ));
        ctx.skip_agent_ids(used_agents);
        if let Some(step) = ctx.resolved.root.steps.get(start) {
            let step = StepId::from(step.id());
            let has_checkpoint = state.checkpoints.iter().any(|c| c.step == step);
            if has_checkpoint && !ctx.rollback_blocked() {
                ctx.restore(&step)?;
            }
        }
        lock(&self.services.executions).insert(execution.clone(), Arc::clone(&ctx));
        if let Err(e) = ctx.set_status(ExecutionStatus::Running, None) {
            lock(&self.services.executions).remove(execution);
            return Err(e);
        }
        let driver = Arc::clone(&ctx);
        let join = tokio::spawn(async move { flow::drive_from(driver, start).await });
        *lock(&ctx.abort) = Some(join.abort_handle());
        Ok(ExecutionHandle {
            id: execution.clone(),
            project: project.clone(),
            ctx,
            join,
        })
    }

    fn live(&self, execution: &ExecutionId) -> Result<Arc<ExecutionCtx>, EngineError> {
        self.services
            .execution(execution)
            .ok_or_else(|| EngineError::UnknownExecution(execution.clone()))
    }

    /// Answers a pending `HumanRequested` (journaled before the step resumes).
    pub fn answer_human(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        answer: HumanAnswer,
    ) -> Result<(), EngineError> {
        self.live(execution)?.answer_human(request, answer)
    }

    /// Answers a pending `PermissionRequested`.
    pub fn answer_permission(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        decision: PermissionDecision,
    ) -> Result<(), EngineError> {
        self.live(execution)?.answer_permission(request, decision)
    }

    /// The human asks a loop to stop after its current step (`until: human`).
    pub fn request_loop_exit(
        &self,
        execution: &ExecutionId,
        step: &StepId,
    ) -> Result<(), EngineError> {
        self.live(execution)?.request_loop_exit(step.clone());
        Ok(())
    }

    /// The human pauses a live execution (§8): no new step, agent turn or sub-agent
    /// starts until [`Engine::resume`]; a turn already running ends first (its session is
    /// kept, so the work resumes where it stopped). Journals `Paused`. Idempotent.
    pub fn pause(&self, execution: &ExecutionId) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        if ctx.control.set_paused(true) {
            ctx.set_status(
                ExecutionStatus::Paused,
                Some("paused by the human".to_owned()),
            )?;
        }
        Ok(())
    }

    /// Resumes a paused execution. Journals `Running`. Idempotent.
    pub fn resume(&self, execution: &ExecutionId) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        if ctx.control.set_paused(false) {
            ctx.set_status(ExecutionStatus::Running, None)?;
        }
        Ok(())
    }

    /// Whether the human paused this live execution.
    pub fn is_paused(&self, execution: &ExecutionId) -> bool {
        self.services
            .execution(execution)
            .is_some_and(|ctx| ctx.control.is_paused())
    }

    /// Journal ids of the steps running now, outermost first (loops and
    /// sub-orchestrations hold the steps they run).
    pub fn running_steps(&self, execution: &ExecutionId) -> Vec<StepId> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.control.running_steps())
            .unwrap_or_default()
    }

    /// "Cancel this step" (§8): `step`, or the innermost running step, stops; its agents
    /// are stopped, its pending requests withdrawn, and it fails with the usual
    /// `on_error` semantics (§7). Returns the cancelled step.
    pub fn cancel_step(
        &self,
        execution: &ExecutionId,
        step: Option<&StepId>,
    ) -> Result<StepId, EngineError> {
        self.live(execution)?.control.cancel_step(step)
    }

    /// "Go back before step `to`" (§8): restores the checkpoint taken before `to` (with a
    /// safety snapshot first) and runs again from there; journals `Rewound`. `to` must have
    /// a checkpoint and belong to the step list of a running step. In current-branch mode,
    /// when other executions share the branch, `force` is needed.
    pub fn rewind(
        &self,
        execution: &ExecutionId,
        to: &StepId,
        force: bool,
    ) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        let has_checkpoint = ctx
            .journal
            .with_state(|s| s.checkpoints.iter().any(|c| &c.step == to));
        if !has_checkpoint {
            return Err(EngineError::NoCheckpoint(to.clone()));
        }
        let blocked = ctx.rollback_blocked();
        if blocked && !force {
            return Err(EngineError::RollbackBlocked);
        }
        ctx.control.rewind(to, blocked)
    }

    /// The quota of `harness` is back: paused executions resume.
    pub fn restore_quota(&self, harness: HarnessKind) {
        self.services
            .scheduler
            .restore_quota(&QuotaKey::harness(harness));
        self.services.quota.restore(harness);
    }

    /// State of a live execution.
    pub fn state(&self, execution: &ExecutionId) -> Option<ExecutionState> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.journal.state())
    }

    /// Agents of a live execution (what `list_agents` shows).
    pub fn agents(&self, execution: &ExecutionId) -> Vec<AgentInfo> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.agents())
            .unwrap_or_default()
    }

    /// Files announced by the agents of a live execution (`claim_file`), by path.
    pub fn claims(
        &self,
        execution: &ExecutionId,
    ) -> std::collections::BTreeMap<String, Vec<AgentId>> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.claims())
            .unwrap_or_default()
    }

    pub fn live_executions(&self) -> Vec<ExecutionId> {
        lock(&self.services.executions).keys().cloned().collect()
    }

    /// Cancels a live execution: its task stops, its agents are released, and
    /// `Cancelled` is journaled.
    pub async fn cancel(&self, execution: &ExecutionId) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        if let Some(abort) = lock(&ctx.abort).take() {
            abort.abort();
        }
        ctx.shutdown_agents().await;
        lock(&self.services.executions).remove(execution);
        ctx.set_status(ExecutionStatus::Cancelled, None)
    }

    /// At service start: marks the unfinished executions of `project` as
    /// `Interrupted` (live ones excepted). Returns their ids.
    pub fn recover_interrupted(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<ExecutionId>, EngineError> {
        let live: Vec<ExecutionId> = self.live_executions();
        crate::recovery::mark_interrupted(&self.services.layout, project, &live)
    }
}
