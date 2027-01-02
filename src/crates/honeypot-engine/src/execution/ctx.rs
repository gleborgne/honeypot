//! Shared state of one running execution: journal, workspace, artifacts, live
//! agents, pending human requests, verdicts, file claims.
//!
//! Every std mutex here guards a short, synchronous critical section and is never
//! held across an `.await`.

mod accounts;
mod agents;
mod approvals;
mod checkpoints;
mod coordination;
mod gates;
mod point_marks;
mod reminders;
mod requests;
mod talks;
mod traced;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use honeypot_config::ResolvedOrchestration;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, PermissionDecision, ProjectId,
    RequestId, StepId, StepState,
};
use honeypot_store::{DataLayout, TaskLayout};
use honeypot_trace::{Family, Tracer};
use tokio::sync::{broadcast, oneshot, watch};
use tokio::task::AbortHandle;

use crate::actions::GitHost;
use crate::artifacts::ArtifactScope;
use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::journal::Journal;
use crate::mcp::McpLink;
use crate::quota::QuotaBoard;
use crate::registry::HarnessRegistry;
use crate::scheduler::{CheckLocks, SchedulerHandle};
use crate::sync::lock;
use crate::tools::{AgentId, VerdictRecord};
use crate::workspace::Workspace;

use super::TaskSpec;
use super::restart::Interrupted;
use super::worktrees::NamedWorktree;

pub(crate) use agents::{AgentEntry, NewAgent, Registered};
pub use gates::{GateEdits, ReviewWords};
pub(crate) use reminders::Due;
pub(crate) use requests::{ParkedRequest, Question};
pub(crate) use talks::Talk;

use approvals::Learned;

/// Engine-wide services shared by every execution.
pub(crate) struct Services {
    pub layout: DataLayout,
    pub harnesses: HarnessRegistry,
    pub scheduler: SchedulerHandle,
    pub check_locks: CheckLocks<PathBuf>,
    pub git_host: Arc<dyn GitHost>,
    pub tracer: Tracer,
    pub events: broadcast::Sender<EngineEvent>,
    pub quota: QuotaBoard,
    /// The agents whose harness is signed out.
    pub sign_in: crate::sign_in::SignInBoard,
    pub executions: Mutex<HashMap<ExecutionId, Arc<ExecutionCtx>>>,
    /// Held while the journal of a run that is not in `executions` is opened to write in it.
    pub reopening: Mutex<()>,
    /// The internal MCP server, when the engine runs one.
    pub mcp: Option<McpLink>,
    /// The live free chats (§9).
    pub chats: crate::chat::Chats,
    /// What the agents are writing, in the runs and in the chats.
    pub typing: Arc<crate::typing::Typing>,
    /// What starts the runs agents ask for, injected by the service.
    pub runs: std::sync::RwLock<Option<Arc<dyn crate::runs::RunHost>>>,
    /// What stores the documents of the tasks, injected by the service.
    pub documents: std::sync::RwLock<Option<Arc<dyn crate::documents::DocumentHost>>>,
    /// What keeps the tasks and the settings, injected by the service.
    pub tasks: std::sync::RwLock<Option<Arc<dyn crate::tasks::TaskHost>>>,
    /// What keeps the accounts, injected by the service.
    pub accounts: std::sync::RwLock<Option<Arc<dyn crate::accounts::AccountHost>>>,
    /// The host of the concierge's tools (§17), injected by the service.
    pub concierge: std::sync::RwLock<Option<Arc<dyn crate::concierge::ConciergeHost>>>,
    /// Set while the service waits to restart for an update.
    pub hold: super::hold::Hold,
}

impl Services {
    pub fn run_host(&self) -> Option<Arc<dyn crate::runs::RunHost>> {
        self.runs
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn document_host(&self) -> Option<Arc<dyn crate::documents::DocumentHost>> {
        self.documents
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn task_host(&self) -> Option<Arc<dyn crate::tasks::TaskHost>> {
        self.tasks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn concierge_host(&self) -> Option<Arc<dyn crate::concierge::ConciergeHost>> {
        self.concierge
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Services {
    pub fn execution(&self, id: &ExecutionId) -> Option<Arc<ExecutionCtx>> {
        lock(&self.executions).get(id).cloned()
    }
}

/// A scope of steps: the root orchestration or a sub-orchestration.
#[derive(Debug, Clone)]
pub(crate) struct Scope {
    /// Prefix of journal step ids: `""` for the root, `"review."` for a child.
    pub prefix: String,
    pub artifacts: ArtifactScope,
    /// `max_agents` of the orchestration (and of its parents): caps the agents working
    /// at once below an agent of this scope.
    pub max_agents: Option<u32>,
}

impl Scope {
    pub fn step_id(&self, local: &str) -> StepId {
        StepId::from(format!("{}{local}", self.prefix))
    }

    /// Scope of a sub-orchestration: its own `max_agents` cannot exceed the parent's.
    pub fn child(&self, step: &str, max_agents: Option<u32>) -> Self {
        Self {
            prefix: format!("{}{step}.", self.prefix),
            artifacts: self.artifacts.child(step),
            max_agents: min_limit(self.max_agents, max_agents),
        }
    }
}

/// The tighter of two optional limits.
pub(crate) fn min_limit(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

enum PendingTx {
    Human(oneshot::Sender<HumanAnswer>),
    Permission(oneshot::Sender<PermissionDecision>),
}

/// A request waiting for the human.
struct Pending {
    tx: PendingTx,
    step: StepId,
    /// Agent run that asked (`ask_human`, permission), if any.
    agent: Option<AgentId>,
    prompt: String,
    /// Tool and input of a permission request.
    permission: Option<(String, serde_json::Value)>,
}

pub(crate) struct ExecutionCtx {
    pub id: ExecutionId,
    pub project: ProjectId,
    pub task: TaskSpec,
    pub resolved: ResolvedOrchestration,
    pub services: Arc<Services>,
    pub journal: Journal,
    /// Where the steps of the run work.
    pub workspace: Arc<Workspace>,
    /// The worktrees agents asked for.
    pub worktrees: Mutex<BTreeMap<String, NamedWorktree>>,
    pub root_scope: Scope,
    /// The folder of the task: this run, its worktrees and its sessions live in it.
    pub folder: TaskLayout,
    pending: Mutex<HashMap<RequestId, Pending>>,
    /// See [`gates::GateHold`].
    gate_hold: Mutex<()>,
    /// The snapshots of the points not taken yet.
    point_queue: point_marks::PointQueue,
    learned: Mutex<HashMap<String, Learned>>,
    /// Where a reviewer went with its shell.
    reached: Mutex<crate::permissions::read_only::Reached>,
    pub(super) agents: Mutex<BTreeMap<AgentId, AgentEntry>>,
    /// Messages the human took back from agents that were not registered again yet. Only used
    /// under the lock of `agents`.
    taken_back: Mutex<BTreeSet<String>>,
    /// The words that opened the conversation are in the journal.
    pub(super) words_said: AtomicBool,
    next_agent: AtomicU64,
    verdicts: Mutex<Vec<(u64, VerdictRecord)>>,
    verdict_counter: AtomicU64,
    /// Wrong answers of a reviewer.
    wrong_answers: AtomicU64,
    claims: Mutex<BTreeMap<String, BTreeSet<AgentId>>>,
    loop_exits: Mutex<HashSet<StepId>>,
    feedback_target: Mutex<Option<StepId>>,
    /// The step the service was cut in, until it goes on (see `restart`).
    restart: Mutex<Option<Interrupted>>,
    /// Held while the agent tree changes shape (see `team`).
    pub spawn_lock: Mutex<()>,
    pub abort: Mutex<Option<AbortHandle>>,
    /// Held while somebody cancels the run.
    pub cancelling: tokio::sync::Mutex<()>,
    /// True once the final status is in the journal.
    pub done: watch::Sender<bool>,
    /// Who keeps the run in memory: its driver, the agents the human talks to.
    talks: Mutex<talks::Talks>,
    /// Pause flag and running steps (human control).
    pub control: super::control::Control,
}

impl ExecutionCtx {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: ExecutionId,
        project: ProjectId,
        task: TaskSpec,
        resolved: ResolvedOrchestration,
        services: Arc<Services>,
        journal: Journal,
        workspace: Workspace,
        folder: TaskLayout,
    ) -> Self {
        let max_agents = resolved.root.max_agents;
        let artifacts_dir = folder.run_artifacts(&id);
        Self {
            id,
            project,
            task,
            resolved,
            services,
            journal,
            workspace: Arc::new(workspace),
            worktrees: Mutex::new(BTreeMap::new()),
            root_scope: Scope {
                prefix: String::new(),
                artifacts: ArtifactScope::root(artifacts_dir),
                max_agents,
            },
            folder,
            pending: Mutex::new(HashMap::new()),
            gate_hold: Mutex::new(()),
            point_queue: point_marks::PointQueue::default(),
            learned: Mutex::new(HashMap::new()),
            reached: Mutex::default(),
            agents: Mutex::new(BTreeMap::new()),
            taken_back: Mutex::default(),
            words_said: AtomicBool::new(false),
            next_agent: AtomicU64::new(1),
            verdicts: Mutex::new(Vec::new()),
            verdict_counter: AtomicU64::new(0),
            wrong_answers: AtomicU64::new(0),
            claims: Mutex::new(BTreeMap::new()),
            loop_exits: Mutex::new(HashSet::new()),
            feedback_target: Mutex::new(None),
            restart: Mutex::new(None),
            spawn_lock: Mutex::new(()),
            abort: Mutex::new(None),
            cancelling: tokio::sync::Mutex::default(),
            done: watch::Sender::new(false),
            talks: Mutex::default(),
            control: super::control::Control::default(),
        }
    }

    /// Status of a running execution that is not waiting on a quota: `Paused` while
    /// the human holds it, `Running` otherwise.
    pub fn active_status(&self) -> ExecutionStatus {
        if self.control.is_paused() {
            ExecutionStatus::Paused
        } else {
            ExecutionStatus::Running
        }
    }

    /// Nothing new starts while the human holds the execution, or while the service is about
    /// to restart.
    pub async fn wait_resumed(&self) {
        while self.is_held() {
            self.control.wait_resumed().await;
            if self.waits_for_update() {
                self.services.hold.released().await;
            }
        }
    }

    /// Whether nothing new may start now.
    pub fn is_held(&self) -> bool {
        self.control.is_paused() || self.waits_for_update()
    }

    /// The service is about to restart, and the run can wait here for it. A step made of steps
    /// goes to its end: a restart would play it again from its beginning.
    pub fn waits_for_update(&self) -> bool {
        self.services.hold.is_on() && !self.control.is_nested()
    }

    /// The process of an agent that waits for longer than this is stopped.
    pub fn long_wait(&self) -> Option<std::time::Duration> {
        self.services
            .scheduler
            .inspect(|s| s.limits().long_wait_after)
    }

    pub fn append(&self, event: ExecutionEvent) -> Result<(), EngineError> {
        let tracer = &self.services.tracer;
        if !tracer.is_on() {
            return self.journal.append(event).map(|_| ());
        }
        let began = Instant::now();
        let written = self.journal.append(event);
        tracer.call(Family::Journal, "run", began.elapsed(), 0);
        self.trace_event(&written?.event);
        Ok(())
    }

    pub fn set_step(
        &self,
        step: &StepId,
        state: StepState,
        reason: Option<String>,
    ) -> Result<(), EngineError> {
        self.append(ExecutionEvent::StepStateChanged {
            step: step.clone(),
            state,
            reason,
        })
    }

    pub fn set_status(
        &self,
        status: ExecutionStatus,
        reason: Option<String>,
    ) -> Result<(), EngineError> {
        self.append(ExecutionEvent::StatusChanged { status, reason })
    }

    pub fn emit(&self, event: EngineEvent) {
        let _ = self.services.events.send(event);
    }

    pub fn set_feedback_target(&self, step: StepId) {
        *lock(&self.feedback_target) = Some(step);
    }

    /// True (once) when `step` is the target of the last rejected `human_gate`.
    pub fn take_feedback_target(&self, step: &StepId) -> bool {
        let mut target = lock(&self.feedback_target);
        if target.as_ref() == Some(step) {
            *target = None;
            true
        } else {
            false
        }
    }

    pub fn set_restart(&self, interrupted: Interrupted) {
        *lock(&self.restart) = Some(interrupted);
    }

    /// `step` goes on where the service stopped: its files are the ones to keep.
    pub fn restarts_in_place(&self, step: &StepId) -> bool {
        lock(&self.restart)
            .as_ref()
            .is_some_and(|r| r.step == *step)
    }

    /// The agents to bring back in `step` (once).
    pub fn take_restart(&self, step: &StepId) -> Option<Interrupted> {
        lock(&self.restart).take_if(|r| r.step == *step)
    }
}
