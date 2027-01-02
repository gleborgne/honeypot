//! The tasks and their board.

use crate::error::{ApiError, ApiResult};
use honeypot_core::{
    DocumentKind, EventEnvelope, ExecutionId, GroupId, ItemCounts, ItemStatus, PlanStatus,
    PlanStep, ProjectId, TaskBoard, TaskEvent, TaskId, TaskState,
};
use honeypot_store::TaskLayout;
use honeypot_trace::Family;
use std::sync::{Arc, Mutex};

use super::{Core, Frame, Journal, lock};

// Keep in sync with TaskState::for_board. New events default to rebuilding.
fn changes_board(event: &TaskEvent) -> bool {
    match event {
        TaskEvent::ItemUpdated { document, .. } | TaskEvent::ItemCommented { document, .. } => {
            document == honeypot_core::projection::TASK_POINTS
        }
        TaskEvent::DocumentPublished { .. }
        | TaskEvent::DocumentDiscussed(_)
        | TaskEvent::DocumentAnswerDelivery(_)
        | TaskEvent::DocumentTryAnswered(_)
        | TaskEvent::TeamAnswered { .. }
        | TaskEvent::Retired {}
        | TaskEvent::MessageSettled { .. } => false,
        _ => true,
    }
}

/// A task: its folder and its journal.
pub struct TaskRuntime {
    pub folder: TaskLayout,
    /// Held while the task is launched, resumed or deleted: one at a time.
    pub gate: tokio::sync::Mutex<()>,
    /// Held while the documents are read or written: their files and the journal agree.
    pub documents: Mutex<()>,
    /// Held while the remarks on a document leave: they leave once.
    pub remarks: tokio::sync::Mutex<()>,
    pub(crate) places: crate::api::PlaceReads,
    pub(super) journal: Mutex<Journal<TaskState>>,
}

impl TaskRuntime {
    pub fn state(&self) -> TaskState {
        lock(&self.journal).state().clone()
    }

    /// Reads the state without a copy. The journal is locked meanwhile.
    pub fn read<T>(&self, read: impl FnOnce(&TaskState) -> T) -> T {
        read(lock(&self.journal).state())
    }

    /// How many documents the task has, and their items.
    pub fn documents_summary(&self) -> (usize, ItemCounts) {
        let journal = lock(&self.journal);
        let documents = &journal.state().documents;
        let items = documents.values().flat_map(|d| &d.items);
        (documents.len(), ItemCounts::of(items))
    }

    /// The items of its plans, as the steps of the task.
    pub fn plan_steps(&self) -> Vec<PlanStep> {
        let journal = lock(&self.journal);
        let documents = journal.state().documents.values();
        documents
            .filter(|d| d.kind == DocumentKind::Plan)
            .flat_map(|d| &d.items)
            .map(|item| PlanStep {
                result: None,
                title: item.title.clone(),
                status: match item.status {
                    ItemStatus::Todo => PlanStatus::Pending,
                    ItemStatus::Doing => PlanStatus::InProgress,
                    ItemStatus::Done | ItemStatus::Verified | ItemStatus::Dropped => {
                        PlanStatus::Completed
                    }
                },
            })
            .collect()
    }
}

/// What a new task starts with.
#[derive(Debug, Default)]
pub struct NewTask {
    pub title: String,
    /// Linked projects, the main one first.
    pub projects: Vec<ProjectId>,
    /// Linked groups: every project inside them is covered too.
    pub groups: Vec<GroupId>,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub ticket_url: Option<String>,
    /// Its text was written by others: a ticket imported from its site (spec §5).
    pub external_content: bool,
}

impl Core {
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

    /// Serialize builders after releasing the journal. Readers keep the last
    /// published snapshot while the next one is assembled.
    pub(super) fn refresh_board(&self) {
        let _writer = lock(&self.board_writer);
        let runtimes: Vec<Arc<TaskRuntime>> = lock(&self.tasks).values().cloned().collect();
        let (order, tree) = {
            let global = lock(&self.global);
            let state = global.state();
            (state.todo_order.clone(), state.tree.clone())
        };
        let states = runtimes.iter().map(|t| t.read(TaskState::for_board));
        let next = Arc::new(TaskBoard::new(states, &order, &tree));
        let old = std::mem::replace(&mut *lock(&self.board), next);
        drop(old);
    }

    /// The projects a task covers, through its groups too.
    pub fn covered_projects(&self, id: &TaskId) -> Vec<ProjectId> {
        let board = self.board();
        board
            .tasks
            .get(id)
            .map_or(Vec::new(), |r| r.projects.clone())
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
        for group in &new.groups {
            self.check_group(group)?;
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
                remarks: tokio::sync::Mutex::default(),
                places: Default::default(),
                journal: Mutex::new(journal),
            }),
        );
        let created = self.append_task(
            &task,
            TaskEvent::TaskCreated {
                task: task.clone(),
                title: new.title,
                projects: new.projects,
                groups: new.groups,
                description: new.description,
                success_criteria: new.success_criteria,
                ticket_url: new.ticket_url,
                external_content: new.external_content,
            },
        );
        if let Err(e) = created {
            lock(&self.tasks).remove(&task);
            return Err(e);
        }
        Ok(task)
    }

    /// The human acts on the task: it is no longer put aside.
    pub fn wake_task(&self, id: &TaskId) -> ApiResult<()> {
        let board = self.board();
        if (board.tasks.get(id)).is_some_and(|record| record.snoozed_at.is_some()) {
            self.append_task(id, TaskEvent::TaskUnsnoozed)?;
        }
        Ok(())
    }

    /// The same, after something of the run was done: a failure here does not undo it.
    pub fn wake_task_of(&self, run: &ExecutionId) {
        let Some(exec) = self.exec_ref(run) else {
            return;
        };
        if let Err(e) = self.wake_task(&exec.task) {
            tracing::warn!(task = %exec.task, error = %e.message, "the task stays put aside");
        }
    }

    pub fn append_task(
        &self,
        id: &TaskId,
        event: TaskEvent,
    ) -> ApiResult<EventEnvelope<TaskEvent>> {
        let runtime = self.task(id)?;
        let envelope = {
            let mut journal = lock(&runtime.journal);
            if journal.state().deleting {
                return Err(ApiError::not_found(
                    "unknown_task",
                    format!("task {id} is being deleted"),
                ));
            }
            let began = std::time::Instant::now();
            let envelope = journal.append(event)?;
            self.tracer
                .call(Family::Journal, "task", began.elapsed(), 0);
            envelope
        };
        crate::traced::task_event(&self.tracer, id, &envelope.event);
        if matches!(envelope.event, TaskEvent::TaskClosed) {
            self.recent.forget(&runtime.folder.runs());
            lock(&self.threads).remove(&runtime.folder.events());
            for run in runtime.read(|s| {
                s.record
                    .as_ref()
                    .map(|r| {
                        r.executions
                            .iter()
                            .map(|e| e.execution.clone())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            }) {
                self.forget_settled(&run);
                self.transcript.forget(&run);
                lock(&self.threads).remove(&runtime.folder.run_events(&run));
            }
        }
        if changes_board(&envelope.event) {
            self.refresh_board();
        }
        if !self.has_subscribers() {
            return Ok(envelope);
        }
        let value = serde_json::to_value(&envelope).map_err(ApiError::internal)?;
        self.publish(Frame::TaskEvent {
            task: id.clone(),
            projects: self.covered_projects(id),
            envelope: value,
        });
        Ok(envelope)
    }

    /// Forgets a task whose folder is gone.
    pub(crate) fn drop_task(&self, id: &TaskId) {
        self.issued.forget(id);
        let Some(runtime) = lock(&self.tasks).remove(id) else {
            return;
        };
        // It left the board when its deletion started.
        let projects = runtime.state().record.map_or(Vec::new(), |r| {
            honeypot_core::groups::task_scope(&self.tree(), &r.own_projects, &r.groups)
        });
        lock(&self.threads).remove(&runtime.folder.events());
        self.recent.forget(&runtime.folder.runs());
        let mut execs = lock(&self.execs);
        let mut cache = lock(&self.exec_cache);
        execs.retain(|execution, exec| {
            let keep = exec.task != *id;
            if !keep {
                cache.remove(execution);
                self.transcript.forget(execution);
                lock(&self.threads).remove(&exec.folder.run_events(execution));
            }
            keep
        });
        drop((execs, cache));
        self.desks.forget(id);
        self.files.forget(id);
        self.batches.forget(id);
        if let Err(e) = lock(&self.visit).keep_tasks(|task| task != id) {
            tracing::warn!(error = %e, "the visit mark cannot be written");
        }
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
}

#[test]
fn only_task_point_items_affect_the_board() {
    let update = |document: &str| TaskEvent::ItemUpdated {
        document: document.into(),
        item: "1".into(),
        status: ItemStatus::Done,
        by: honeypot_core::Actor::Human,
        note: None,
        agent: None,
    };
    assert!(changes_board(&update(
        honeypot_core::projection::TASK_POINTS
    )));
    assert!(!changes_board(&update("plan")));
}

#[test]
#[ignore = "microbenchmark: cargo test --lib board_refresh_cost -- --ignored --nocapture"]
fn board_refresh_cost() {
    use honeypot_core::projection::Projection;
    use std::{hint::black_box, time::Instant};

    let states: Vec<_> = (0..1000)
        .map(|i| {
            let mut state = TaskState::default();
            state.apply(&EventEnvelope {
                v: 1,
                seq: 1,
                ts: jiff::Timestamp::UNIX_EPOCH,
                event: TaskEvent::TaskCreated {
                    task: format!("task-{i}").into(),
                    title: format!("Task {i}"),
                    projects: vec![],
                    groups: vec![],
                    description: String::new(),
                    success_criteria: vec![],
                    ticket_url: None,
                    external_content: false,
                },
            });
            state
        })
        .collect();
    let event = TaskEvent::ItemCommented {
        document: "plan".into(),
        item: "1".into(),
        text: "ok".into(),
        by: honeypot_core::Actor::Human,
    };
    for unconditional in [true, false] {
        let start = Instant::now();
        let mut builds = 0;
        for _ in 0..100 {
            if unconditional || changes_board(black_box(&event)) {
                let board = TaskBoard::new(
                    states.iter().map(TaskState::for_board),
                    &[],
                    &Default::default(),
                );
                assert_eq!(black_box(board).tasks.len(), states.len());
                builds += 1;
            }
        }
        eprintln!("{builds} rebuilds in {:?}", start.elapsed());
        assert_eq!(builds, if unconditional { 100 } else { 0 });
    }
}
