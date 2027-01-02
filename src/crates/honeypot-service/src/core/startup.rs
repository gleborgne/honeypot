//! Startup of the core: journals, projections, recovery.

use crate::accounts::Accounts;
use crate::batches::Batches;
use crate::config::{Clock, SnapshotPolicy};
use crate::file_count::FileCounts;
use crate::folder_marks::FolderMarks;
use crate::task_concierge::{Desks, Timings};
use honeypot_config::review_run::REVIEW_RUN;
use honeypot_core::{GlobalState, ProjectId, ProjectState, TaskBoard, TaskId, TaskState};
use honeypot_engine::{Engine, EngineConfig, GitHost, HarnessRegistry};
use honeypot_harness::account::HarnessAccount;
use honeypot_store::{DataLayout, StallAlertSettings, StoreError, TaskLayout, VisitStore};
use honeypot_trace::Tracer;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::{broadcast, watch};

use super::{
    Core, ExecRef, FRAME_CHANNEL_CAPACITY, Journal, ProjectRuntime, TaskRuntime, load_catalog, lock,
};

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

/// What the engine reaches outside of HoneyPot.
pub struct Outside {
    /// The sign-ins of the machine HoneyPot can use.
    pub logins: Vec<Arc<HarnessAccount>>,
    pub harnesses: HarnessRegistry,
    pub git_host: Arc<dyn GitHost>,
    pub tickets: Arc<dyn honeypot_workspace::tickets::TicketReader>,
    pub tracer: Tracer,
}

impl Core {
    /// Startup (spec §3): load the root folder, open the journals, restore the
    /// projections, mark unfinished executions `Interrupted`, create the engine.
    pub fn open(
        layout: DataLayout,
        root: PathBuf,
        outside: Outside,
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
        let accounts = Accounts::open(&layout, outside.harnesses.clone(), outside.logins);
        let engine = Engine::try_new(
            EngineConfig::new(layout.clone(), outside.harnesses)
                .with_mcp(mcp_addr)
                .with_git_host(Arc::clone(&outside.git_host))
                .with_tracer(outside.tracer.clone()),
        )
        .context("starting the engine and its MCP server")?;
        let concierge =
            crate::concierge::ConciergeRuntime::open(&layout, clock.now(), time_zone.clone())
                .context("reading the concierge journal")?;
        let visit = VisitStore::open(&layout, clock.now());
        let (frames, _) = broadcast::channel(FRAME_CHANNEL_CAPACITY);
        let (shutdown, _) = watch::channel(false);

        let mut core = Self {
            layout,
            root,
            engine,
            git_host: outside.git_host,
            tickets: outside.tickets,
            tracer: outside.tracer,
            policy,
            catalog: RwLock::new(Arc::new(catalog)),
            global: Mutex::new(global),
            projects: Mutex::new(HashMap::new()),
            tasks: Mutex::new(BTreeMap::new()),
            board_writer: Mutex::new(()),
            board: Mutex::new(Arc::new(TaskBoard::default())),
            execs: Mutex::new(HashMap::new()),
            exec_cache: Mutex::default(),
            threads: Mutex::default(),
            recent: Default::default(),
            transcript: Default::default(),
            chat_digests: Mutex::default(),
            live: broadcast::channel(FRAME_CHANNEL_CAPACITY).0,
            frames,
            shutdown,
            startup: StartupReport {
                global_snapshot,
                ..StartupReport::default()
            },
            watcher: Mutex::new(None),
            clock,
            time_zone,
            stall_settings: RwLock::new(StallAlertSettings::default()),
            concierge,
            accounts,
            desks: Desks::new(concierge_timings),
            visit: Mutex::new(visit),
            files: FileCounts::default(),
            folder_marks: FolderMarks::default(),
            batches: Batches::new(concierge_timings.group),
            kept: Default::default(),
            online: Default::default(),
            issued: Default::default(),
            turns: Default::default(),
            update: Default::default(),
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
        let kept = {
            let tasks = lock(&core.tasks);
            lock(&core.visit).keep_tasks(|task| tasks.contains_key(task))
        };
        if let Err(e) = kept {
            tracing::warn!(error = %e, "the visit mark cannot be written");
        }
        if !core.startup.interrupted.is_empty() {
            tracing::warn!(executions = ?core.startup.interrupted, "executions marked interrupted");
        }
        Ok(Arc::new(core))
    }

    pub(super) fn open_project(&self, id: &ProjectId) -> Result<Option<u64>, StoreError> {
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
                        reviews: false,
                    },
                );
            }
        }
        for review in &record.agent_reviews {
            let exec = ExecRef {
                project: review.project.clone(),
                task: task.clone(),
                folder: folder.clone(),
                orchestration: REVIEW_RUN.to_owned(),
                reviews: true,
            };
            self.register_execution(review.execution.clone(), exec);
        }
        lock(&self.tasks).insert(
            task.clone(),
            Arc::new(TaskRuntime {
                folder: folder.clone(),
                gate: tokio::sync::Mutex::default(),
                documents: Mutex::default(),
                remarks: tokio::sync::Mutex::default(),
                places: Default::default(),
                journal: Mutex::new(journal),
            }),
        );
        Ok(Some((task, snapshot)))
    }
}
