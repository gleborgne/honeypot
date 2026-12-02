//! Workstreams (§8, "Chantiers dans d'autres projets"): how the state of a workstream
//! reads from its parent task, and how the parts of a task add up.
//!
//! The parent task shows the state of its most urgent part, in this order:
//! your turn → problem → runs → waiting → done.

use serde::{Deserialize, Serialize};

use crate::ExecutionStatus;

/// The state family of a task or a workstream, most urgent first (the derived order is
/// the urgency order: `YourTurn < Problem < Runs < Waiting < Done`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateFamily {
    /// A decision waits for the human (question, review, permission, launch approval).
    YourTurn,
    /// Failed, interrupted, paused (by the human or a quota).
    Problem,
    /// Agents work.
    Runs,
    /// Not started, or queued for a slot.
    Waiting,
    /// Succeeded, cancelled or refused.
    Done,
}

impl StateFamily {
    /// Family of a task from the status of its latest execution (`None` = never started).
    pub fn of_execution(status: Option<ExecutionStatus>) -> Self {
        match status {
            None | Some(ExecutionStatus::Queued) => Self::Waiting,
            Some(ExecutionStatus::Running) => Self::Runs,
            Some(ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview) => Self::YourTurn,
            Some(
                ExecutionStatus::Failed
                | ExecutionStatus::Interrupted
                | ExecutionStatus::PausedQuota
                | ExecutionStatus::Paused,
            ) => Self::Problem,
            Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled) => Self::Done,
        }
    }

    /// The most urgent family of `parts` (`None` when there is none).
    pub fn most_urgent(parts: impl IntoIterator<Item = Self>) -> Option<Self> {
        parts.into_iter().min()
    }
}

/// How a workstream ended, as `wait_task` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkstreamEnd {
    Done,
    Failed,
    Cancelled,
    /// The human refused to launch it.
    Refused,
}

impl WorkstreamEnd {
    /// The end of a workstream whose latest execution has `status`; `None` while it may
    /// still go on (interrupted executions can be resumed).
    pub fn of_execution(status: ExecutionStatus) -> Option<Self> {
        match status {
            ExecutionStatus::Succeeded => Some(Self::Done),
            ExecutionStatus::Failed => Some(Self::Failed),
            ExecutionStatus::Cancelled => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_urgent_part_wins() {
        use StateFamily as F;
        assert_eq!(
            F::most_urgent([F::Done, F::Runs, F::Waiting]),
            Some(F::Runs)
        );
        assert_eq!(F::most_urgent([F::Runs, F::YourTurn]), Some(F::YourTurn));
        assert_eq!(F::most_urgent([F::Waiting, F::Problem]), Some(F::Problem));
        assert_eq!(F::most_urgent([]), None);
        assert_eq!(F::of_execution(None), F::Waiting);
        assert_eq!(
            F::of_execution(Some(ExecutionStatus::WaitingReview)),
            F::YourTurn
        );
        assert_eq!(
            F::of_execution(Some(ExecutionStatus::Interrupted)),
            F::Problem
        );
        assert_eq!(serde_json::to_value(F::YourTurn).unwrap(), "your_turn");
    }

    #[test]
    fn only_settled_executions_end_a_workstream() {
        assert_eq!(
            WorkstreamEnd::of_execution(ExecutionStatus::Succeeded),
            Some(WorkstreamEnd::Done)
        );
        assert_eq!(
            WorkstreamEnd::of_execution(ExecutionStatus::Interrupted),
            None
        );
    }
}
