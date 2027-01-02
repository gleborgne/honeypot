//! The state of the running service: journals (single writer), projected states,
//! the catalog, the engine and the live event hub.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use honeypot_config::{Catalog, load_root, validate::validate};
use honeypot_core::projection::ThreadEntry;
use honeypot_core::{ChatId, ExecutionId, GlobalState, ProjectId, TaskBoard, TaskId};
use honeypot_engine::{Engine, GitHost};
use honeypot_store::{DataLayout, StallAlertSettings, VisitStore};
use honeypot_trace::Tracer;
use tokio::sync::{broadcast, watch};

use crate::accounts::Accounts;
use crate::api::{ChatDigest, Issued};
use crate::batches::Batches;
use crate::config::{Clock, SnapshotPolicy};
use crate::file_count::FileCounts;
use crate::folder_marks::FolderMarks;
use crate::online::OnlineDesk;
use crate::task_concierge::{Desks, Kept};
use crate::update_hold::UpdateDesk;

mod cache;
mod executions;
mod frames;
mod groups;
mod journal;
mod listeners;
mod projects;
mod recent;
pub(crate) mod scope;
mod startup;
mod tasks;

pub use executions::{ExecRef, StoredProposal};
pub use frames::Frame;
pub use journal::Journal;
pub use projects::ProjectRuntime;
pub use startup::{Outside, StartupReport};
pub use tasks::{NewTask, TaskRuntime};

/// Locks a std mutex, ignoring poisoning (critical sections keep the data consistent
/// and are never held across an `.await`).
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const FRAME_CHANNEL_CAPACITY: usize = 1024;

/// The size of a journal, and the thread it held then.
type CachedThread = (u64, Arc<Vec<ThreadEntry>>);
type ThreadSlot = Arc<Mutex<Option<CachedThread>>>;

pub struct Core {
    pub layout: DataLayout,
    pub root: PathBuf,
    pub engine: Engine,
    /// The one of the engine: asked before a run starts what it could never do.
    pub(crate) git_host: Arc<dyn GitHost>,
    pub(crate) tickets: Arc<dyn honeypot_workspace::tickets::TicketReader>,
    pub(crate) tracer: Tracer,
    policy: SnapshotPolicy,
    catalog: RwLock<Arc<Catalog>>,
    global: Mutex<Journal<GlobalState>>,
    projects: Mutex<HashMap<ProjectId, Arc<ProjectRuntime>>>,
    tasks: Mutex<BTreeMap<TaskId, Arc<TaskRuntime>>>,
    board_writer: Mutex<()>,
    /// Published snapshot of tasks, to-do order and groups.
    board: Mutex<Arc<TaskBoard>>,
    execs: Mutex<HashMap<ExecutionId, ExecRef>>,
    exec_cache: Mutex<cache::Cache<ExecutionId, Arc<executions::Settled>, 256>>,
    /// What each task or run brings to the thread of its task, with the size of the journal it was
    /// read from.
    pub(crate) threads: Mutex<cache::Cache<PathBuf, ThreadSlot, 64>>,
    recent: recent::Recent,
    pub(crate) transcript: crate::api::TranscriptCache,
    /// What the lists show of each chat, with the size of the journal it was read from.
    pub(crate) chat_digests: Mutex<cache::Cache<ChatId, (u64, Arc<ChatDigest>), 256>>,
    live: broadcast::Sender<Arc<frames::LiveFrame>>,
    frames: broadcast::Sender<Arc<Frame>>,
    shutdown: watch::Sender<bool>,
    pub startup: StartupReport,
    pub(crate) watcher: Mutex<Option<notify::RecommendedWatcher>>,
    /// The time of the time-based rules (stall alerts, overdue decisions).
    clock: Clock,
    /// Where the days of the recurring tasks start.
    pub(crate) time_zone: jiff::tz::TimeZone,
    /// Stall alert thresholds of the machine settings, updated by `PUT /settings`.
    stall_settings: RwLock<StallAlertSettings>,
    /// The concierge (spec §17): its journal, its wake-up, its settings.
    pub(crate) concierge: crate::concierge::ConciergeRuntime,
    pub(crate) accounts: Accounts,
    /// What the concierge of each task looks at.
    pub(crate) desks: Desks,
    pub(crate) visit: Mutex<VisitStore>,
    pub(crate) files: FileCounts,
    pub(crate) folder_marks: FolderMarks,
    pub(crate) batches: Batches,
    /// The texts the small jobs wrote for a screen.
    pub(crate) kept: Kept,
    pub(crate) online: OnlineDesk,
    /// The versions of the code the reviews showed.
    pub(crate) issued: Issued,
    pub(crate) update: Mutex<UpdateDesk>,
    /// What the human is writing now, by the id the client gave it.
    pub(crate) turns: crate::api::Turns,
}

fn load_catalog(root: &Path) -> Catalog {
    let mut catalog = load_root(root);
    validate(&mut catalog);
    catalog
}

impl Core {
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
        let frame = Arc::new(frame);
        if self.live.receiver_count() > 0 {
            let _ = self
                .live
                .send(Arc::new(frames::LiveFrame::new(frame.clone())));
        }
        let _ = self.frames.send(frame);
    }

    fn has_subscribers(&self) -> bool {
        self.live.receiver_count() > 0 || self.frames.receiver_count() > 0
    }

    pub(crate) fn subscribe_live(&self) -> broadcast::Receiver<Arc<frames::LiveFrame>> {
        self.live.subscribe()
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

    pub(crate) fn is_stopping(&self) -> bool {
        *self.shutdown.borrow()
    }

    /// Clean shutdown: snapshot every journal. Executions are left as they are: they
    /// will be marked `interrupted` at the next start (§14).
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
