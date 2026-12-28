//! Execution states and kanban columns (spec §8).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// State of an orchestration step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Waiting for a slot in the scheduler.
    Queued,
    Running,
    /// Waiting for a human (question, approval, permission).
    WaitingHuman,
    Succeeded,
    Failed,
    Skipped,
}

/// What an agent does in an execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    /// The agent of an `agent` step.
    StepAgent,
    /// The supervisor of a `supervised` step.
    Supervisor,
    /// An agent created by another agent.
    SubAgent,
}

/// State of an agent of an execution (a cockpit lane).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentRunStatus {
    /// Waiting for a scheduler slot.
    Queued,
    Running,
    /// Its turn is over but agents it created still work: it is woken up with their results.
    Asleep,
    /// The human stopped its turn: it waits for their next message.
    WaitingMessage,
    /// Its harness is signed out: it goes on after the sign-in.
    WaitingSignIn,
    Succeeded,
    Failed,
}

impl AgentRunStatus {
    /// Not finished yet (waiting, working or asleep).
    pub fn is_live(self) -> bool {
        !matches!(self, Self::Succeeded | Self::Failed)
    }
}

/// Overall state of an execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatus {
    Queued,
    Running,
    /// `human_gate` of kind `question`, `ask_human`, permission, loop at its maximum, step failure.
    WaitingAnswer,
    /// `human_gate` of kind `review`.
    WaitingReview,
    PausedQuota,
    /// The service stopped during the execution.
    Interrupted,
    Succeeded,
    Failed,
    Cancelled,
    /// Paused by the human: nothing new starts until they resume (a running agent
    /// turn ends first). Shown in the "in progress" column.
    Paused,
}

/// Kanban column. It is **computed** from the current execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KanbanColumn {
    Todo,
    InProgress,
    WaitingAnswer,
    ToReview,
    Done,
    Failed,
    Cancelled,
    PausedQuota,
    Interrupted,
}

impl KanbanColumn {
    /// Column of a task given the state of its latest execution (`None` = never started).
    pub fn from_execution(status: Option<ExecutionStatus>) -> Self {
        match status {
            None => Self::Todo,
            Some(ExecutionStatus::Queued | ExecutionStatus::Running | ExecutionStatus::Paused) => {
                Self::InProgress
            }
            Some(ExecutionStatus::WaitingAnswer) => Self::WaitingAnswer,
            Some(ExecutionStatus::WaitingReview) => Self::ToReview,
            Some(ExecutionStatus::PausedQuota) => Self::PausedQuota,
            Some(ExecutionStatus::Interrupted) => Self::Interrupted,
            Some(ExecutionStatus::Succeeded) => Self::Done,
            Some(ExecutionStatus::Failed) => Self::Failed,
            Some(ExecutionStatus::Cancelled) => Self::Cancelled,
        }
    }

    /// The same, knowing whether agents work now: the human may write to an agent of a finished
    /// execution. The execution stays finished, but the task is in progress until the agent ends.
    pub fn of_task(status: Option<ExecutionStatus>, agents_at_work: bool) -> Self {
        match Self::from_execution(status) {
            Self::Done | Self::Failed | Self::Cancelled | Self::Interrupted if agents_at_work => {
                Self::InProgress
            }
            column => column,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_is_derived_from_execution() {
        assert_eq!(KanbanColumn::from_execution(None), KanbanColumn::Todo);
        assert_eq!(
            KanbanColumn::from_execution(Some(ExecutionStatus::WaitingReview)),
            KanbanColumn::ToReview
        );
    }

    #[test]
    fn a_finished_task_is_in_progress_while_an_agent_works() {
        use ExecutionStatus as S;
        for status in [S::Succeeded, S::Failed, S::Cancelled, S::Interrupted].map(Some) {
            assert_eq!(
                KanbanColumn::of_task(status, true),
                KanbanColumn::InProgress
            );
            assert_eq!(
                KanbanColumn::of_task(status, false),
                KanbanColumn::from_execution(status)
            );
        }
        // A task that waits for the human still does, whoever works beside.
        assert_eq!(
            KanbanColumn::of_task(Some(S::WaitingReview), true),
            KanbanColumn::ToReview
        );
    }
}
