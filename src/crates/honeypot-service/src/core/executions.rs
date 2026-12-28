//! What the core knows of the executions, and the tasks their agents propose.

use honeypot_core::{ExecutionId, ExecutionState, ExecutionStatus, ProjectId, TaskEvent, TaskId};
use honeypot_engine::tools::TaskProposal;
use honeypot_store::{SnapshotStore, TaskLayout};
use serde::Serialize;
use std::sync::{Arc, Mutex};

use super::{Core, lock};

/// One restore at a time for a given run. Removing this slot on resume or deletion
/// detaches any restore still in flight, so it cannot repopulate the new cache.
#[derive(Default)]
pub(super) struct Settled(Mutex<Option<Arc<ExecutionState>>>);

impl Settled {
    fn get(&self, restore: impl FnOnce() -> Option<ExecutionState>) -> Option<Arc<ExecutionState>> {
        let mut cached = lock(&self.0);
        if let Some(state) = cached.as_ref() {
            return Some(Arc::clone(state));
        }
        let state = Arc::new(restore()?);
        if state.is_finished() || state.lifecycle == ExecutionStatus::Interrupted {
            *cached = Some(Arc::clone(&state));
        }
        Some(state)
    }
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
    /// The run of a reviewer, not a work of the task. Its orchestration says nothing of it: a
    /// recipe of the human may have the same name.
    pub reviews: bool,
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

impl Core {
    // -- executions ---------------------------------------------------------

    pub fn exec_ref(&self, id: &ExecutionId) -> Option<ExecRef> {
        lock(&self.execs).get(id).cloned()
    }

    /// The journal of every execution.
    pub fn run_journals(&self) -> Vec<(ExecutionId, std::path::PathBuf)> {
        let execs = lock(&self.execs);
        (execs.iter())
            .map(|(id, exec)| (id.clone(), exec.folder.run_events(id)))
            .collect()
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
        self.restored(id).map(Arc::unwrap_or_clone)
    }

    fn restored(&self, id: &ExecutionId) -> Option<Arc<ExecutionState>> {
        let slot = lock(&self.exec_cache).get(id).cloned();
        let slot = match slot {
            Some(slot) => slot,
            None => {
                // Same order as task deletion. Unknown ids never grow the cache.
                let runs = lock(&self.execs);
                runs.get(id)?;
                Arc::clone(lock(&self.exec_cache).entry(id.clone()).or_default())
            }
        };
        slot.get(|| self.restore_execution(id))
    }

    fn restore_execution(&self, id: &ExecutionId) -> Option<ExecutionState> {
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
        if settled
            && restored.seq > 0
            && restored.from_snapshot != Some(restored.seq)
            && store.write(restored.seq, &state).is_ok()
        {
            let _ = store.prune(self.policy.keep);
        }
        Some(state)
    }

    /// Reads the state of an execution without a copy. `read` must not call the core: its locks
    /// are held meanwhile.
    pub fn read_exec<T>(&self, id: &ExecutionId, read: impl Fn(&ExecutionState) -> T) -> Option<T> {
        if let Some(found) = self.engine.read_state(id, &read) {
            return Some(found);
        }
        self.restored(id).as_deref().map(read)
    }

    pub fn exec_status(&self, id: &ExecutionId) -> Option<ExecutionStatus> {
        self.read_exec(id, |s| s.status())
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn concurrent_readers_restore_a_settled_run_once() {
        let slot = Settled::default();
        let calls = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let state = slot
                        .get(|| {
                            calls.fetch_add(1, Ordering::Relaxed);
                            Some(ExecutionState {
                                lifecycle: ExecutionStatus::Succeeded,
                                ..Default::default()
                            })
                        })
                        .unwrap();
                    assert!(state.is_finished());
                });
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn missing_and_unfinished_runs_are_retried() {
        let slot = Settled::default();
        assert!(slot.get(|| None).is_none());
        let running = slot
            .get(|| {
                Some(ExecutionState {
                    lifecycle: ExecutionStatus::Running,
                    ..Default::default()
                })
            })
            .unwrap();
        assert!(!running.is_finished());
        assert!(slot.get(|| None).is_none());
    }
}
