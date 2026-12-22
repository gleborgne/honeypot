//! The state of the running service: journals (single writer), projected states,
//! the catalog, the engine and the live event hub.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use honeypot_config::{Catalog, load_root, validate::validate};
use honeypot_core::projection::ThreadEntry;
use honeypot_core::{
    ChatId, DocumentKind, EventEnvelope, ExecutionId, ExecutionState, ExecutionStatus, GlobalEvent,
    GlobalState, ItemCounts, ProjectEvent, ProjectId, ProjectState, Projection, TaskBoard,
    TaskEvent, TaskId, TaskState,
};
use honeypot_engine::tools::TaskProposal;
use honeypot_engine::{Engine, EngineConfig, EngineEvent, HarnessRegistry};
use honeypot_store::{
    DataLayout, EventLog, SnapshotStore, StallAlertSettings, StoreError, TaskLayout,
};
use serde::Serialize;
use tokio::sync::{broadcast, watch};

use crate::config::{Clock, SnapshotPolicy};
use crate::error::{ApiError, ApiResult};
use crate::task_concierge::{Desks, Timings};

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

/// A task: its folder and its journal.
pub struct TaskRuntime {
    pub folder: TaskLayout,
    /// Held while the task is launched, resumed or deleted: one at a time.
    pub gate: tokio::sync::Mutex<()>,
    /// Held while the documents are read or written: their files and the journal agree.
    pub documents: Mutex<()>,
    journal: Mutex<Journal<TaskState>>,
}

impl TaskRuntime {
    pub fn state(&self) -> TaskState {
        lock(&self.journal).state().clone()
    }

    /// How many documents the task has, their items, and those of its plans only.
    pub fn documents_summary(&self) -> (usize, ItemCounts, ItemCounts) {
        let journal = lock(&self.journal);
        let documents = &journal.state().documents;
        let items = documents.values().flat_map(|d| &d.items);
        let plans = documents.values().filter(|d| d.kind == DocumentKind::Plan);
        (
            documents.len(),
            ItemCounts::of(items),
            ItemCounts::of(plans.flat_map(|d| &d.items)),
        )
    }
}

/// What a new task starts with.
#[derive(Debug, Default)]
pub struct NewTask {
    pub title: String,
    /// Linked projects, the main one first.
    pub projects: Vec<ProjectId>,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub ticket_url: Option<String>,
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
    /// A durable event of a task journal.
    TaskEvent {
        task: TaskId,
        /// Projects linked to the task.
        projects: Vec<ProjectId>,
        envelope: serde_json::Value,
    },
    /// The task and its folder are gone.
    TaskDeleted {
        task: TaskId,
        projects: Vec<ProjectId>,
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
    /// The human now has questions the concierge of the task was looking at.
    QuestionsReleased {
        task: TaskId,
    },
    /// The subscriber was too slow: deltas were dropped, catch up from the journals.
    Lagged {
        skipped: u64,
    },
}

/// Which project, task and orchestration an execution belongs to.
#[derive(Debug, Clone)]
pub struct ExecRef {
    /// The project whose configuration it runs with.
    pub project: ProjectId,
    pub task: TaskId,
    /// Folder of the task.
    pub folder: TaskLayout,
    pub orchestration: String,
}

/// A task proposed by an agent (`propose_task`), waiting in the inbox.
#[derive(Debug, Clone, Serialize)]
pub struct StoredProposal {
    pub id: String,
    pub project: ProjectId,
    /// The task whose agent proposed it.
    pub task: TaskId,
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
    /// The same for each task.
    pub task_snapshots: BTreeMap<String, Option<u64>>,
    /// Executions marked `interrupted` at startup.
    pub interrupted: Vec<String>,
}

/// The size of a journal, and the thread it held then.
type CachedThread = (u64, Arc<Vec<ThreadEntry>>);

pub struct Core {
    pub layout: DataLayout,
    pub root: PathBuf,
    pub engine: Engine,
    policy: SnapshotPolicy,
    catalog: RwLock<Arc<Catalog>>,
    global: Mutex<Journal<GlobalState>>,
    projects: Mutex<HashMap<ProjectId, Arc<ProjectRuntime>>>,
    tasks: Mutex<BTreeMap<TaskId, Arc<TaskRuntime>>>,
    /// Every task side by side, rebuilt at each change of a task or of the to-do order.
    board: Mutex<Arc<TaskBoard>>,
    execs: Mutex<HashMap<ExecutionId, ExecRef>>,
    exec_cache: Mutex<HashMap<ExecutionId, ExecutionState>>,
    /// What each run brings to the thread of its task, with the size of the journal it was
    /// read from.
    pub(crate) threads: Mutex<HashMap<ExecutionId, CachedThread>>,
    frames: broadcast::Sender<Arc<Frame>>,
    shutdown: watch::Sender<bool>,
    pub startup: StartupReport,
    pub(crate) watcher: Mutex<Option<notify::RecommendedWatcher>>,
    /// The time of the time-based rules (stall alerts, overdue decisions).
    clock: Clock,
    /// Stall alert thresholds of the machine settings, updated by `PUT /settings`.
    stall_settings: RwLock<StallAlertSettings>,
    /// The concierge (spec §17): its journal, its wake-up, its settings.
    pub(crate) concierge: crate::concierge::ConciergeRuntime,
    /// What the concierge of each task looks at.
    pub(crate) desks: Desks,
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
        concierge_timings: Timings,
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

        let migrated = honeypot_store::migrate_to_task_folders(&layout)
            .context("moving the tasks to one folder per task")?;
        if migrated.tasks > 0 {
            tracing::info!(?migrated, "the tasks now have one folder each");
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
            tasks: Mutex::new(BTreeMap::new()),
            board: Mutex::new(Arc::new(TaskBoard::default())),
            execs: Mutex::new(HashMap::new()),
            exec_cache: Mutex::new(HashMap::new()),
            threads: Mutex::default(),
            frames,
            shutdown,
            startup: StartupReport {
                global_snapshot,
                ..StartupReport::default()
            },
            watcher: Mutex::new(None),
            clock,
            stall_settings: RwLock::new(StallAlertSettings::default()),
            concierge,
            desks: Desks::new(concierge_timings),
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

        let folders = core
            .layout
            .task_folders()
            .context("listing the task folders")?;
        for folder in folders {
            match core.open_task(&folder) {
                Ok(Some((task, snapshot))) => {
                    core.startup
                        .task_snapshots
                        .insert(task.to_string(), snapshot);
                }
                Ok(None) => {
                    tracing::warn!(folder = %folder.dir().display(), "a task folder without a task is ignored");
                }
                Err(e) => {
                    tracing::error!(folder = %folder.dir().display(), error = %e, "cannot open the task journal");
                }
            }
            // Unfinished executions were cut by the stop of the service (§14).
            match core.engine.recover_interrupted(&folder) {
                Ok(ids) => core
                    .startup
                    .interrupted
                    .extend(ids.into_iter().map(|i| i.to_string())),
                Err(e) => {
                    tracing::error!(folder = %folder.dir().display(), error = %e, "recovery failed");
                }
            }
        }
        core.refresh_board();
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
        lock(&self.projects).insert(
            id.clone(),
            Arc::new(ProjectRuntime {
                journal: Mutex::new(journal),
            }),
        );
        Ok(snapshot)
    }

    /// Opens the journal of a task folder. `None` when it holds no task: its creation was
    /// cut before the first event.
    fn open_task(&self, folder: &TaskLayout) -> Result<Option<(TaskId, Option<u64>)>, StoreError> {
        let (journal, snapshot) =
            Journal::<TaskState>::open(folder.events(), folder.snapshots(), self.policy)?;
        let (Some(task), Some(record)) = (&journal.state().task, &journal.state().record) else {
            return Ok(None);
        };
        let task = task.clone();
        {
            let mut execs = lock(&self.execs);
            for e in &record.executions {
                execs.insert(
                    e.execution.clone(),
                    ExecRef {
                        project: e.project.clone(),
                        task: task.clone(),
                        folder: folder.clone(),
                        orchestration: e.orchestration.clone(),
                    },
                );
            }
        }
        lock(&self.tasks).insert(
            task.clone(),
            Arc::new(TaskRuntime {
                folder: folder.clone(),
                gate: tokio::sync::Mutex::default(),
                documents: Mutex::default(),
                journal: Mutex::new(journal),
            }),
        );
        Ok(Some((task, snapshot)))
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
        let reordered = matches!(event, GlobalEvent::TodoReordered { .. });
        let envelope = lock(&self.global).append(event)?;
        if reordered {
            self.refresh_board();
        }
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
        let envelope = lock(&runtime.journal).append(event)?;
        self.publish(Frame::ProjectEvent {
            project: id.clone(),
            envelope: serde_json::to_value(&envelope).map_err(ApiError::internal)?,
        });
        Ok(envelope)
    }

    // -- tasks --------------------------------------------------------------

    /// Every task, of every project.
    pub fn board(&self) -> Arc<TaskBoard> {
        Arc::clone(&lock(&self.board))
    }

    /// The board, for a request about `project`: refused when it is not added. It still
    /// holds the tasks of the other projects (dependencies cross them).
    pub fn project_board(&self, project: &ProjectId) -> ApiResult<Arc<TaskBoard>> {
        self.project(project)?;
        Ok(self.board())
    }

    /// Called after every write, once its journal is released. The lock is held while the
    /// states are read, so a board never replaces a more recent one.
    fn refresh_board(&self) {
        let mut board = lock(&self.board);
        let runtimes: Vec<Arc<TaskRuntime>> = lock(&self.tasks).values().cloned().collect();
        let order = lock(&self.global).state().todo_order.clone();
        *board = Arc::new(TaskBoard::new(runtimes.iter().map(|t| t.state()), &order));
    }

    pub fn task(&self, id: &TaskId) -> ApiResult<Arc<TaskRuntime>> {
        lock(&self.tasks)
            .get(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found("unknown_task", format!("no task {id}")))
    }

    /// Creates the folder of a task and writes its first event.
    pub fn create_task(&self, new: NewTask) -> ApiResult<TaskId> {
        for project in &new.projects {
            self.project(project)?;
        }
        let task = TaskId::new();
        let folder = self.layout.new_task(&task, &new.title);
        let (journal, _) =
            Journal::<TaskState>::open(folder.events(), folder.snapshots(), self.policy)?;
        lock(&self.tasks).insert(
            task.clone(),
            Arc::new(TaskRuntime {
                folder,
                gate: tokio::sync::Mutex::default(),
                documents: Mutex::default(),
                journal: Mutex::new(journal),
            }),
        );
        let created = self.append_task(
            &task,
            TaskEvent::TaskCreated {
                task: task.clone(),
                title: new.title,
                projects: new.projects,
                description: new.description,
                success_criteria: new.success_criteria,
                ticket_url: new.ticket_url,
                external_content: false,
            },
        );
        if let Err(e) = created {
            lock(&self.tasks).remove(&task);
            return Err(e);
        }
        Ok(task)
    }

    pub fn append_task(
        &self,
        id: &TaskId,
        event: TaskEvent,
    ) -> ApiResult<EventEnvelope<TaskEvent>> {
        let runtime = self.task(id)?;
        let (envelope, projects) = {
            let mut journal = lock(&runtime.journal);
            if journal.state().deleting {
                return Err(ApiError::not_found(
                    "unknown_task",
                    format!("task {id} is being deleted"),
                ));
            }
            let envelope = journal.append(event)?;
            let projects = journal
                .state()
                .record
                .as_ref()
                .map(|r| r.projects.clone())
                .unwrap_or_default();
            (envelope, projects)
        };
        self.refresh_board();
        let value = serde_json::to_value(&envelope).map_err(ApiError::internal)?;
        self.publish(Frame::TaskEvent {
            task: id.clone(),
            projects,
            envelope: value,
        });
        Ok(envelope)
    }

    /// Forgets a task whose folder is gone.
    pub(crate) fn drop_task(&self, id: &TaskId) {
        let Some(runtime) = lock(&self.tasks).remove(id) else {
            return;
        };
        let projects = runtime.state().record.map_or(Vec::new(), |r| r.projects);
        let mut execs = lock(&self.execs);
        let mut cache = lock(&self.exec_cache);
        execs.retain(|execution, exec| {
            let keep = exec.task != *id;
            if !keep {
                cache.remove(execution);
                lock(&self.threads).remove(execution);
            }
            keep
        });
        drop((execs, cache));
        self.desks.forget(id);
        self.refresh_board();
        self.publish(Frame::TaskDeleted {
            task: id.clone(),
            projects,
        });
    }

    /// The tasks whose deletion was cut by a stop of the service.
    pub(crate) fn deleting_tasks(&self) -> Vec<TaskId> {
        let runtimes: Vec<Arc<TaskRuntime>> = lock(&self.tasks).values().cloned().collect();
        runtimes
            .iter()
            .map(|t| t.state())
            .filter(|s| s.deleting)
            .filter_map(|s| s.task)
            .collect()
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
    pub fn exec_state(&self, id: &ExecutionId) -> Option<ExecutionState> {
        if let Some(state) = self.engine.state(id) {
            return Some(state);
        }
        if let Some(state) = lock(&self.exec_cache).get(id) {
            return Some(state.clone());
        }
        let folder = self.exec_ref(id)?.folder;
        let path = folder.run_events(id);
        if !path.is_file() {
            return None;
        }
        let store = SnapshotStore::new(folder.run_snapshots(id));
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

    pub fn exec_status(&self, id: &ExecutionId) -> Option<ExecutionStatus> {
        self.exec_state(id).map(|s| s.status())
    }

    // -- proposals ----------------------------------------------------------

    /// Journals a proposal of an agent in its task; it stays in the inbox until the
    /// human accepts or dismisses it.
    pub fn add_proposal(&self, execution: &ExecutionId, proposal: TaskProposal) {
        let Some(exec) = self.exec_ref(execution) else {
            return;
        };
        let event = TaskEvent::TaskProposed {
            proposal: uuid::Uuid::new_v4().to_string(),
            execution: execution.clone(),
            title: proposal.title,
            description: proposal.description,
            success_criteria: proposal.success_criteria,
            proposed_by: proposal.proposed_by,
            step: proposal.step,
        };
        if let Err(e) = self.append_task(&exec.task, event) {
            tracing::warn!(error = %e.message, "cannot journal a task proposal");
        }
    }

    /// The proposals waiting for the human, oldest first.
    pub fn proposals(&self) -> Vec<StoredProposal> {
        let mut all: Vec<StoredProposal> = self
            .board()
            .proposals
            .iter()
            .filter_map(|(id, p)| {
                let exec = self.exec_ref(&p.execution)?;
                Some(StoredProposal {
                    id: id.clone(),
                    project: exec.project,
                    task: exec.task,
                    execution: p.execution.clone(),
                    proposal: TaskProposal {
                        title: p.title.clone(),
                        description: p.description.clone(),
                        success_criteria: p.success_criteria.clone(),
                        proposed_by: p.proposed_by.clone(),
                        step: p.step.clone(),
                    },
                    proposed_at: p.proposed_at,
                })
            })
            .collect();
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
        let runtimes: Vec<Arc<TaskRuntime>> = lock(&self.tasks).values().cloned().collect();
        for runtime in runtimes {
            if let Err(e) = lock(&runtime.journal).snapshot() {
                tracing::warn!(error = %e, "task snapshot failed");
            }
        }
    }
}
