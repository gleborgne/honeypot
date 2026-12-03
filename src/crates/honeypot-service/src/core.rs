//! The state of the running service: journals (single writer), projected states,
//! the catalog, the engine and the live event hub.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use honeypot_config::{Catalog, load_root, validate::validate};
use honeypot_core::{
    ChatId, EventEnvelope, ExecutionId, ExecutionState, ExecutionStatus, GlobalEvent, GlobalState,
    ProjectEvent, ProjectId, ProjectState, Projection, TaskId, TaskParent,
};
use honeypot_engine::tools::TaskProposal;
use honeypot_engine::{Engine, EngineConfig, EngineEvent, HarnessRegistry};
use honeypot_store::{DataLayout, EventLog, SnapshotStore, StallAlertSettings, StoreError};
use serde::Serialize;
use tokio::sync::{broadcast, watch};

use crate::config::{Clock, SnapshotPolicy};
use crate::error::{ApiError, ApiResult};

/// Locks a std mutex, ignoring poisoning (critical sections keep the data consistent
/// and are never held across an `.await`).
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const FRAME_CHANNEL_CAPACITY: usize = 1024;

// ---------------------------------------------------------------------------
// Journal + projection + snapshots
// ---------------------------------------------------------------------------

/// A journal opened for writing, with the state projected from it.
pub struct Journal<P: Projection> {
    log: EventLog<P::Event>,
    state: P,
    snapshots: SnapshotStore,
    last_seq: u64,
    since_snapshot: u64,
    policy: SnapshotPolicy,
}

impl<P: Projection> Journal<P> {
    /// Opens the journal and rebuilds the state: latest usable snapshot + replay of
    /// the tail. Also returns the snapshot used, if any.
    pub fn open(
        path: PathBuf,
        snapshots_dir: PathBuf,
        policy: SnapshotPolicy,
    ) -> Result<(Self, Option<u64>), StoreError> {
        let (log, events) = EventLog::<P::Event>::open(&path)?;
        let snapshots = SnapshotStore::new(snapshots_dir);
        let restored = snapshots.restore_from_events::<P>(&events)?;
        let since_snapshot = restored.seq - restored.from_snapshot.unwrap_or(0);
        Ok((
            Self {
                log,
                state: restored.state,
                snapshots,
                last_seq: restored.seq,
                since_snapshot,
                policy,
            },
            restored.from_snapshot,
        ))
    }

    pub fn state(&self) -> &P {
        &self.state
    }

    pub fn append(&mut self, event: P::Event) -> Result<EventEnvelope<P::Event>, StoreError> {
        let envelope = self.log.append(event)?;
        self.state.apply(&envelope);
        self.last_seq = envelope.seq;
        self.since_snapshot += 1;
        if self.since_snapshot >= self.policy.every
            && let Err(e) = self.snapshot()
        {
            tracing::warn!(path = %self.log.path().display(), error = %e, "snapshot failed");
        }
        Ok(envelope)
    }

    /// Writes a snapshot of the current state and prunes the old ones.
    pub fn snapshot(&mut self) -> Result<(), StoreError> {
        if self.last_seq == 0 || self.since_snapshot == 0 {
            return Ok(());
        }
        self.snapshots.write(self.last_seq, &self.state)?;
        self.snapshots.prune(self.policy.keep)?;
        self.since_snapshot = 0;
        Ok(())
    }
}

pub struct ProjectRuntime {
    journal: Mutex<Journal<ProjectState>>,
}

impl ProjectRuntime {
    pub fn state(&self) -> ProjectState {
        lock(&self.journal).state().clone()
    }
}

// ---------------------------------------------------------------------------
// Workstream index
// ---------------------------------------------------------------------------

/// Parent task → workstreams, and back, across projects.
#[derive(Default)]
struct WorkstreamIndex {
    children: HashMap<(ProjectId, TaskId), BTreeSet<(ProjectId, TaskId)>>,
    parents: HashMap<(ProjectId, TaskId), TaskParent>,
}

impl WorkstreamIndex {
    fn insert(&mut self, project: &ProjectId, task: &TaskId, parent: &TaskParent) {
        self.children
            .entry((parent.project.clone(), parent.task.clone()))
            .or_default()
            .insert((project.clone(), task.clone()));
        self.parents
            .insert((project.clone(), task.clone()), parent.clone());
    }

    fn remove(&mut self, project: &ProjectId, task: &TaskId, parent: &TaskParent) {
        let key = (parent.project.clone(), parent.task.clone());
        if let Some(children) = self.children.get_mut(&key) {
            children.remove(&(project.clone(), task.clone()));
            if children.is_empty() {
                self.children.remove(&key);
            }
        }
        self.parents.remove(&(project.clone(), task.clone()));
    }
}

/// The task a project event is about, if any.
fn event_task(event: &ProjectEvent) -> Option<TaskId> {
    let value = serde_json::to_value(event).ok()?;
    value.get("task")?.as_str().map(TaskId::from)
}

// ---------------------------------------------------------------------------
// Live frames (everything that is not an engine event)
// ---------------------------------------------------------------------------

/// Frames the service itself publishes on the WebSocket, next to the engine events.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    Hello {
        version: &'static str,
    },
    ProjectEvent {
        project: ProjectId,
        envelope: serde_json::Value,
    },
    GlobalEvent {
        envelope: serde_json::Value,
    },
    /// A durable event of a free chat journal (§9).
    ChatEvent {
        project: ProjectId,
        chat: ChatId,
        envelope: serde_json::Value,
    },
    CatalogReloaded {
        errors: usize,
        warnings: usize,
    },
    /// The app wrote a file of the root folder (`api::config`). Sent after the reload.
    ConfigChanged {
        /// `project`, `prompt`, `agent` or `orchestration`.
        kind: &'static str,
        /// Agent or orchestration name, or project key.
        name: String,
        /// Project the file lives in (`None` = root level).
        project: Option<String>,
        path: PathBuf,
        /// `false` when the file was deleted.
        exists: bool,
    },
    /// Something changed in a workstream (§8): its task, its launch, its questions or its
    /// execution. Tagged with the parent task so a client showing the parent can refresh.
    WorkstreamChanged {
        parent_project: ProjectId,
        parent_task: TaskId,
        project: ProjectId,
        task: TaskId,
        #[serde(skip_serializing_if = "Option::is_none")]
        execution: Option<ExecutionId>,
        /// The `type` of the journal event that caused it (`status_changed`,
        /// `workstream_progress_reported`…).
        cause: String,
    },
    /// The stall alerts shown in the inbox, or its overdue decisions, changed (spec §17).
    /// Checked periodically, since the rules depend on time.
    StallAlertsChanged {
        /// Ids of the visible alerts.
        alerts: Vec<String>,
        /// Requests of the overdue decisions.
        overdue: Vec<String>,
    },
    /// The concierge's status, today's wake-ups or its last digest changed (spec §17):
    /// read `GET /concierge` again.
    ConciergeChanged,
    /// The subscriber was too slow: deltas were dropped, catch up from the journals.
    Lagged {
        skipped: u64,
    },
}

/// Which project, task and orchestration an execution belongs to.
#[derive(Debug, Clone)]
pub struct ExecRef {
    pub project: ProjectId,
    pub task: TaskId,
    pub orchestration: String,
}

/// A task proposed by an agent (`propose_task`), waiting in the inbox.
#[derive(Debug, Clone, Serialize)]
pub struct StoredProposal {
    pub id: String,
    pub project: ProjectId,
    pub execution: ExecutionId,
    pub proposal: TaskProposal,
    pub proposed_at: jiff::Timestamp,
}

/// What startup did, for `GET /api/v1/status`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct StartupReport {
    /// Snapshot the global state was restored from.
    pub global_snapshot: Option<u64>,
    /// Snapshot each project state was restored from (`null` = full replay).
    pub project_snapshots: BTreeMap<String, Option<u64>>,
    /// Executions marked `interrupted` at startup.
    pub interrupted: Vec<String>,
}

pub struct Core {
    pub layout: DataLayout,
    pub root: PathBuf,
    pub engine: Engine,
    policy: SnapshotPolicy,
    catalog: RwLock<Arc<Catalog>>,
    global: Mutex<Journal<GlobalState>>,
    projects: Mutex<HashMap<ProjectId, Arc<ProjectRuntime>>>,
    execs: Mutex<HashMap<ExecutionId, ExecRef>>,
    exec_cache: Mutex<HashMap<ExecutionId, ExecutionState>>,
    frames: broadcast::Sender<Arc<Frame>>,
    shutdown: watch::Sender<bool>,
    pub startup: StartupReport,
    /// Workstreams by parent task, across projects (§8). Rebuilt from the journals at
    /// startup, kept up to date on every append.
    workstreams: Mutex<WorkstreamIndex>,
    /// Bumped at every workstream change (`wait_task` sleeps on it).
    workstream_changes: watch::Sender<u64>,
    pub(crate) watcher: Mutex<Option<notify::RecommendedWatcher>>,
    /// The time of the time-based rules (stall alerts, overdue decisions).
    clock: Clock,
    /// Stall alert thresholds of the machine settings, updated by `PUT /settings`.
    stall_settings: RwLock<StallAlertSettings>,
    /// The concierge (spec §17): its journal, its wake-up, its settings.
    pub(crate) concierge: crate::concierge::ConciergeRuntime,
}

fn load_catalog(root: &Path) -> Catalog {
    let mut catalog = load_root(root);
    validate(&mut catalog);
    catalog
}

impl Core {
    /// Startup (spec §3): load the root folder, open the journals, restore the
    /// projections, mark unfinished executions `Interrupted`, create the engine.
    pub fn open(
        layout: DataLayout,
        root: PathBuf,
        harnesses: HarnessRegistry,
        policy: SnapshotPolicy,
        clock: Clock,
        time_zone: jiff::tz::TimeZone,
    ) -> anyhow::Result<Arc<Self>> {
        use anyhow::Context;
        std::fs::create_dir_all(layout.root()).context("creating the data folder")?;
        let catalog = load_catalog(&root);
        if catalog.has_errors() {
            tracing::warn!(
                diagnostics = catalog.diagnostics.len(),
                "the root folder has validation errors (see /api/v1/catalog/diagnostics)"
            );
        }

        let (global, global_snapshot) =
            Journal::<GlobalState>::open(layout.global_events(), layout.global_snapshots(), policy)
                .context("reading the global journal")?;
        // The internal MCP server listens on loopback, on a free port chosen by the OS:
        // every agent session gets its URL and a session token from the engine.
        let mcp_addr = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        let engine =
            Engine::try_new(EngineConfig::new(layout.clone(), harnesses).with_mcp(mcp_addr))
                .context("starting the engine and its MCP server")?;
        let concierge = crate::concierge::ConciergeRuntime::open(&layout, clock.now(), time_zone)
            .context("reading the concierge journal")?;
        let (frames, _) = broadcast::channel(FRAME_CHANNEL_CAPACITY);
        let (shutdown, _) = watch::channel(false);

        let mut core = Self {
            layout,
            root,
            engine,
            policy,
            catalog: RwLock::new(Arc::new(catalog)),
            global: Mutex::new(global),
            projects: Mutex::new(HashMap::new()),
            execs: Mutex::new(HashMap::new()),
            exec_cache: Mutex::new(HashMap::new()),
            frames,
            shutdown,
            startup: StartupReport {
                global_snapshot,
                ..StartupReport::default()
            },
            watcher: Mutex::new(None),
            workstreams: Mutex::new(WorkstreamIndex::default()),
            workstream_changes: watch::channel(0).0,
            clock,
            stall_settings: RwLock::new(StallAlertSettings::default()),
            concierge,
        };

        let added: Vec<ProjectId> = lock(&core.global)
            .state()
            .projects
            .keys()
            .cloned()
            .collect();
        for id in added {
            match core.open_project(&id) {
                Ok(snapshot) => {
                    core.startup
                        .project_snapshots
                        .insert(id.to_string(), snapshot);
                }
                Err(e) => {
                    tracing::error!(project = %id, error = %e, "cannot open the project journal")
                }
            }
        }

        // Unfinished executions were cut by the stop of the service (§14). Every project
        // folder is scanned, also those removed from the global list.
        let projects_dir = core.layout.root().join("projects");
        let mut names: Vec<String> = std::fs::read_dir(&projects_dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        // Workstreams whose project is no longer added still count for their parent.
        for name in &names {
            let id = ProjectId::from(name.as_str());
            if lock(&core.projects).contains_key(&id) {
                continue;
            }
            let path = core.layout.project_events(&id);
            if !path.is_file() {
                continue;
            }
            match honeypot_store::read_from::<ProjectEvent>(path, 1) {
                Ok(events) => core.index_project(&id, &ProjectState::replay(&events)),
                Err(e) => {
                    tracing::warn!(project = %name, error = %e, "cannot read a removed project")
                }
            }
        }
        for name in names {
            match core
                .engine
                .recover_interrupted(&ProjectId::from(name.as_str()))
            {
                Ok(ids) => core
                    .startup
                    .interrupted
                    .extend(ids.into_iter().map(|i| i.to_string())),
                Err(e) => tracing::error!(project = %name, error = %e, "recovery failed"),
            }
        }
        if !core.startup.interrupted.is_empty() {
            tracing::warn!(executions = ?core.startup.interrupted, "executions marked interrupted");
        }
        Ok(Arc::new(core))
    }

    fn open_project(&self, id: &ProjectId) -> Result<Option<u64>, StoreError> {
        let (journal, snapshot) = Journal::<ProjectState>::open(
            self.layout.project_events(id),
            self.layout.project_snapshots(id),
            self.policy,
        )?;
        {
            let mut execs = lock(&self.execs);
            for (task, record) in &journal.state().tasks {
                for e in &record.executions {
                    execs.insert(
                        e.execution.clone(),
                        ExecRef {
                            project: id.clone(),
                            task: task.clone(),
                            orchestration: e.orchestration.clone(),
                        },
                    );
                }
            }
        }
        self.index_project(id, journal.state());
        lock(&self.projects).insert(
            id.clone(),
            Arc::new(ProjectRuntime {
                journal: Mutex::new(journal),
            }),
        );
        Ok(snapshot)
    }

    // -- catalog ------------------------------------------------------------

    pub fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(
            &self
                .catalog
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    /// The human name of a project (`name` of its `project.yaml`); `None` when the project
    /// is not in the root folder.
    pub fn project_name(&self, project: &ProjectId) -> Option<String> {
        self.catalog()
            .projects
            .get(project.as_str())
            .map(|e| e.config.value.name.clone())
    }

    /// Re-reads the root folder. Running executions keep their frozen configuration.
    pub fn reload_catalog(&self) -> Arc<Catalog> {
        let catalog = Arc::new(load_catalog(&self.root));
        *self
            .catalog
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::clone(&catalog);
        let errors = catalog
            .diagnostics
            .iter()
            .filter(|d| d.severity == honeypot_config::Severity::Error)
            .count();
        self.publish(Frame::CatalogReloaded {
            errors,
            warnings: catalog.diagnostics.len() - errors,
        });
        catalog
    }

    // -- clock and stall alert settings ---------------------------------------

    pub fn now(&self) -> jiff::Timestamp {
        self.clock.now()
    }

    pub fn stall_settings(&self) -> StallAlertSettings {
        *self
            .stall_settings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_stall_settings(&self, settings: StallAlertSettings) {
        *self
            .stall_settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
    }

    // -- live hub -----------------------------------------------------------

    pub fn publish(&self, frame: Frame) {
        // No subscriber is not an error.
        let _ = self.frames.send(Arc::new(frame));
    }

    pub fn subscribe_frames(&self) -> broadcast::Receiver<Arc<Frame>> {
        self.frames.subscribe()
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn signal_shutdown(&self) {
        let _ = self.shutdown.send(true);
    }

    // -- global journal -----------------------------------------------------

    pub fn global_state(&self) -> GlobalState {
        lock(&self.global).state().clone()
    }

    pub fn append_global(&self, event: GlobalEvent) -> ApiResult<EventEnvelope<GlobalEvent>> {
        let envelope = lock(&self.global).append(event)?;
        self.publish(Frame::GlobalEvent {
            envelope: serde_json::to_value(&envelope).map_err(ApiError::internal)?,
        });
        Ok(envelope)
    }

    /// Adds a project of the catalog to the active list and opens its journal.
    pub fn add_project(&self, id: &ProjectId) -> ApiResult<bool> {
        let catalog = self.catalog();
        let Some(entry) = catalog.projects.get(id.as_str()) else {
            return Err(ApiError::not_found(
                "unknown_project",
                format!("no project {id} in the root folder"),
            ));
        };
        if lock(&self.global).state().projects.contains_key(id) {
            return Ok(false);
        }
        self.open_project(id)?;
        self.append_global(GlobalEvent::ProjectAdded {
            project: id.clone(),
            home_dir: entry.home_dir.clone(),
        })?;
        Ok(true)
    }

    pub fn remove_project(&self, id: &ProjectId) -> ApiResult<()> {
        self.project(id)?;
        let live = self
            .engine
            .live_executions()
            .into_iter()
            .any(|e| self.exec_ref(&e).is_some_and(|r| r.project == *id));
        if live {
            return Err(ApiError::conflict(
                "project_busy",
                format!("project {id} has running executions"),
            ));
        }
        self.append_global(GlobalEvent::ProjectRemoved {
            project: id.clone(),
        })?;
        if let Some(runtime) = lock(&self.projects).remove(id) {
            let _ = lock(&runtime.journal).snapshot();
        }
        Ok(())
    }

    // -- project journals ---------------------------------------------------

    /// The runtime of an **added** project.
    pub fn project(&self, id: &ProjectId) -> ApiResult<Arc<ProjectRuntime>> {
        lock(&self.projects).get(id).cloned().ok_or_else(|| {
            ApiError::not_found("unknown_project", format!("project {id} is not added"))
        })
    }

    pub fn project_ids(&self) -> Vec<ProjectId> {
        let mut ids: Vec<ProjectId> = lock(&self.projects).keys().cloned().collect();
        ids.sort();
        ids
    }

    /// The projects whose journal is open (added to the service).
    pub fn open_projects(&self) -> Vec<ProjectId> {
        let mut ids: Vec<ProjectId> = lock(&self.projects).keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn project_state(&self, id: &ProjectId) -> ApiResult<ProjectState> {
        Ok(self.project(id)?.state())
    }

    pub fn append_project(
        &self,
        id: &ProjectId,
        event: ProjectEvent,
    ) -> ApiResult<EventEnvelope<ProjectEvent>> {
        let runtime = self.project(id)?;
        let (envelope, parent) = {
            let mut journal = lock(&runtime.journal);
            // A deleted task leaves the index: read its parent before it goes.
            let deleted = match &event {
                ProjectEvent::TaskDeleted { task } => journal
                    .state()
                    .tasks
                    .get(task)
                    .and_then(|r| r.parent.clone())
                    .map(|p| (task.clone(), p)),
                _ => None,
            };
            let envelope = journal.append(event)?;
            let task = event_task(&envelope.event);
            let parent = task.as_ref().and_then(|t| {
                journal
                    .state()
                    .tasks
                    .get(t)
                    .and_then(|r| r.parent.clone())
                    .map(|p| (t.clone(), p))
            });
            if let Some((task, p)) = &deleted {
                lock(&self.workstreams).remove(id, task, p);
            }
            if let Some((task, p)) = &parent {
                lock(&self.workstreams).insert(id, task, p);
            }
            (envelope, parent.or(deleted))
        };
        let value = serde_json::to_value(&envelope).map_err(ApiError::internal)?;
        if let Some((task, p)) = parent {
            let field = |name: &str| {
                value
                    .get("event")
                    .and_then(|e| e.get(name))
                    .and_then(|t| t.as_str())
                    .map(str::to_owned)
            };
            let cause = field("type").unwrap_or_default();
            let execution = field("execution").map(ExecutionId::from);
            self.workstream_changed(&p, id, &task, execution, cause);
        }
        self.publish(Frame::ProjectEvent {
            project: id.clone(),
            envelope: value,
        });
        Ok(envelope)
    }

    // -- workstreams --------------------------------------------------------

    fn index_project(&self, id: &ProjectId, state: &ProjectState) {
        let mut index = lock(&self.workstreams);
        for (task, record) in &state.tasks {
            if let Some(parent) = &record.parent {
                index.insert(id, task, parent);
            }
        }
    }

    /// Workstreams of the task `task` of `project` (project, task), in a stable order.
    pub fn workstreams_of(&self, project: &ProjectId, task: &TaskId) -> Vec<(ProjectId, TaskId)> {
        lock(&self.workstreams)
            .children
            .get(&(project.clone(), task.clone()))
            .map(|c| c.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// The parent of a workstream task, from the index (no journal read).
    pub fn parent_of(&self, project: &ProjectId, task: &TaskId) -> Option<TaskParent> {
        lock(&self.workstreams)
            .parents
            .get(&(project.clone(), task.clone()))
            .cloned()
    }

    /// Wakes `wait_task` and tells the clients (WebSocket) the parent changed.
    pub fn workstream_changed(
        &self,
        parent: &TaskParent,
        project: &ProjectId,
        task: &TaskId,
        execution: Option<ExecutionId>,
        cause: String,
    ) {
        self.workstream_changes
            .send_modify(|n| *n = n.wrapping_add(1));
        self.publish(Frame::WorkstreamChanged {
            parent_project: parent.project.clone(),
            parent_task: parent.task.clone(),
            project: project.clone(),
            task: task.clone(),
            execution,
            cause,
        });
    }

    pub fn subscribe_workstream_changes(&self) -> watch::Receiver<u64> {
        self.workstream_changes.subscribe()
    }

    /// How long a question of a workstream waits for the parent supervisor before it
    /// goes to the human: `parent_answer_timeout_minutes` of the parent project.
    pub fn question_timeout(&self, parent_project: &ProjectId) -> std::time::Duration {
        let minutes = self.catalog().projects.get(parent_project.as_str()).map_or(
            honeypot_config::model::ProjectConfig::DEFAULT_PARENT_ANSWER_TIMEOUT_MINUTES,
            |e| e.config.value.parent_answer_timeout_minutes(),
        );
        std::time::Duration::from_secs(u64::from(minutes) * 60)
    }

    // -- executions ---------------------------------------------------------

    pub fn exec_ref(&self, id: &ExecutionId) -> Option<ExecRef> {
        lock(&self.execs).get(id).cloned()
    }

    /// Drops the cached state of a settled execution that runs again (a resumed one).
    pub fn forget_settled(&self, id: &ExecutionId) {
        lock(&self.exec_cache).remove(id);
    }

    pub fn register_execution(&self, id: ExecutionId, exec: ExecRef) {
        lock(&self.execs).insert(id, exec);
    }

    /// State of an execution: in memory when live, otherwise rebuilt from its
    /// snapshot and journal (finished states are cached).
    pub fn exec_state(&self, project: &ProjectId, id: &ExecutionId) -> Option<ExecutionState> {
        if let Some(state) = self.engine.state(id) {
            return Some(state);
        }
        if let Some(state) = lock(&self.exec_cache).get(id) {
            return Some(state.clone());
        }
        let path = self.layout.execution_events(project, id);
        if !path.is_file() {
            return None;
        }
        let store = SnapshotStore::new(self.layout.execution_snapshots(project, id));
        let restored = match store.restore::<ExecutionState>(&path) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(execution = %id, error = %e, "cannot read the execution journal");
                return None;
            }
        };
        let state = restored.state;
        let settled = state.is_finished() || state.lifecycle == ExecutionStatus::Interrupted;
        if settled {
            if restored.seq > 0
                && restored.from_snapshot != Some(restored.seq)
                && store.write(restored.seq, &state).is_ok()
            {
                let _ = store.prune(self.policy.keep);
            }
            lock(&self.exec_cache).insert(id.clone(), state.clone());
        }
        Some(state)
    }

    pub fn exec_status(&self, project: &ProjectId, id: &ExecutionId) -> Option<ExecutionStatus> {
        self.exec_state(project, id).map(|s| s.status())
    }

    // -- proposals ----------------------------------------------------------

    /// Journals a proposal of an agent in its project; it stays in the inbox until the
    /// human accepts or dismisses it.
    pub fn add_proposal(&self, execution: &ExecutionId, proposal: TaskProposal) {
        let Some(exec) = self.exec_ref(execution) else {
            return;
        };
        let event = ProjectEvent::TaskProposed {
            proposal: uuid::Uuid::new_v4().to_string(),
            execution: execution.clone(),
            title: proposal.title,
            description: proposal.description,
            success_criteria: proposal.success_criteria,
            proposed_by: proposal.proposed_by,
            step: proposal.step,
        };
        if let Err(e) = self.append_project(&exec.project, event) {
            tracing::warn!(error = %e.message, "cannot journal a task proposal");
        }
    }

    /// The proposals waiting for the human, oldest first, across the projects.
    pub fn proposals(&self) -> Vec<StoredProposal> {
        let mut all = Vec::new();
        for project in self.project_ids() {
            let Ok(state) = self.project_state(&project) else {
                continue;
            };
            for (id, p) in state.proposals {
                all.push(StoredProposal {
                    id,
                    project: project.clone(),
                    execution: p.execution,
                    proposal: TaskProposal {
                        title: p.title,
                        description: p.description,
                        success_criteria: p.success_criteria,
                        proposed_by: p.proposed_by,
                        step: p.step,
                    },
                    proposed_at: p.proposed_at,
                });
            }
        }
        all.sort_by_key(|p| p.proposed_at);
        all
    }

    pub fn find_proposal(&self, id: &str) -> Option<StoredProposal> {
        self.proposals().into_iter().find(|p| p.id == id)
    }

    // -- background + shutdown ----------------------------------------------

    /// Forwards what the engine emits that the service must remember (task proposals).
    pub fn spawn_engine_listener(self: &Arc<Self>) {
        self.spawn_chat_forwarder();
        let core = Arc::clone(self);
        let mut rx = core.engine.subscribe();
        let mut stop = core.subscribe_shutdown();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    event = rx.recv() => match event {
                        Ok(EngineEvent::Journal { execution, envelope }) => {
                            crate::api::on_execution_event(&core, &execution, &envelope.event);
                        }
                        Ok(EngineEvent::TaskProposed { execution, proposal }) => {
                            core.add_proposal(&execution, proposal);
                        }
                        Ok(EngineEvent::PermissionLearned { execution, agent, tool, rule, scope, .. }) => {
                            // "Always allow" is written to the root folder (spec §5).
                            let core = Arc::clone(&core);
                            tokio::task::spawn_blocking(move || {
                                core.persist_learned(&execution, &agent, &tool, &rule, scope);
                            });
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        });
    }

    /// Forwards the chat journal events to the WebSocket frames.
    fn spawn_chat_forwarder(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let mut rx = core.engine.subscribe_chats();
        let mut stop = core.subscribe_shutdown();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    event = rx.recv() => match event {
                        Ok(event) => {
                            let Ok(envelope) = serde_json::to_value(&event.envelope) else {
                                continue;
                            };
                            core.publish(Frame::ChatEvent {
                                project: event.project,
                                chat: event.chat,
                                envelope,
                            });
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            core.publish(Frame::Lagged { skipped });
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        });
    }

    /// Clean shutdown: snapshot every journal. Executions are left as they are: they
    /// will be marked `interrupted` at the next start (§14), and the agent processes
    /// die with the service (`kill_on_drop`, job objects).
    pub fn snapshot_all(&self) {
        if let Err(e) = lock(&self.global).snapshot() {
            tracing::warn!(error = %e, "global snapshot failed");
        }
        let runtimes: Vec<Arc<ProjectRuntime>> = lock(&self.projects).values().cloned().collect();
        for runtime in runtimes {
            if let Err(e) = lock(&runtime.journal).snapshot() {
                tracing::warn!(error = %e, "project snapshot failed");
            }
        }
    }
}
