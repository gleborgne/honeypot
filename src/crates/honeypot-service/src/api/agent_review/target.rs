//! What a review is about: the run of the human whose code there is to read, and its changes.

use honeypot_core::agent_review::ReviewScope;
use honeypot_core::projection::{ExecutionState, TaskRecord};
use honeypot_core::{ExecutionId, ExecutionStatus, HarnessKind, RequestId, TaskId};

use crate::api::review::changes_of;
use crate::api::task_activity::activity;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// The run to review.
pub struct Target {
    pub run: ExecutionId,
    pub exec: ExecRef,
    pub state: ExecutionState,
}

impl Target {
    /// The run that waits for the review of the human, else the last one that worked.
    pub fn of(core: &Core, record: &TaskRecord) -> Option<Self> {
        let runs = record.human_executions().rev();
        let mut runs: Vec<Self> = runs.filter_map(|run| Self::this(core, run)).collect();
        let waits = runs.iter().position(|t| t.request().is_some()).unwrap_or(0);
        (waits < runs.len()).then(|| runs.swap_remove(waits))
    }

    pub fn this(core: &Core, run: &ExecutionId) -> Option<Self> {
        let state = core.exec_state(run)?;
        state.workspace.as_ref()?;
        Some(Self {
            run: run.clone(),
            exec: core.exec_ref(run)?,
            state,
        })
    }

    /// The gate where the human reviews the work.
    pub fn request(&self) -> Option<RequestId> {
        let mut pending = self.state.pending.iter();
        pending
            .find(|(_, p)| p.kind.waiting_status() == ExecutionStatus::WaitingReview)
            .map(|(request, _)| request.clone())
    }

    /// What did the work: the first agent of the run.
    pub fn harness(&self) -> Option<HarnessKind> {
        self.state.agents.values().find_map(|a| a.harness)
    }

    /// The patch of `scope`, never empty. Reads Git: off the async threads.
    pub fn patch(&self, core: &Core, task: &TaskId, scope: ReviewScope) -> ApiResult<String> {
        let bases = match scope {
            ReviewScope::All => None,
            ReviewScope::LastBatch => {
                let bases = crate::batches::before_last(core, task, &self.run);
                Some(bases.ok_or_else(|| {
                    ApiError::conflict("no_last_batch", "what the last batch changed is not known")
                })?)
            }
        };
        let patch = changes_of(&self.run, &self.exec, &self.state, bases.as_ref())?;
        if files_in(&patch) == 0 {
            return Err(ApiError::conflict(
                "nothing_to_review",
                "no code changed in this scope",
            ));
        }
        Ok(patch)
    }
}

/// How many files a patch changes.
pub fn files_in(patch: &str) -> usize {
    let lines = patch.lines();
    lines.filter(|l| l.starts_with("diff --git ")).count()
}

/// The task and its run, when a review may start now. The caller holds the gate of the task to
/// start one.
pub fn ready(core: &Core, record: &TaskRecord) -> ApiResult<Target> {
    if record.is_closed() {
        return Err(ApiError::conflict("task_closed", "reopen the task first"));
    }
    if (record.agent_review.as_ref()).is_some_and(|r| r.is_running()) {
        return Err(ApiError::conflict(
            "review_running",
            "an agent already reviews this task",
        ));
    }
    if at_work(core, record) {
        return Err(ApiError::conflict(
            "agent_working",
            "an agent still works on the task",
        ));
    }
    Target::of(core, record)
        .ok_or_else(|| ApiError::conflict("nothing_to_review", "no run of this task has any code"))
}

/// The code may still move.
fn at_work(core: &Core, record: &TaskRecord) -> bool {
    activity(core, record).agents > 0
        || record.executions.iter().any(|run| {
            matches!(
                core.exec_status(&run.execution),
                Some(ExecutionStatus::Queued | ExecutionStatus::Running)
            )
        })
}
