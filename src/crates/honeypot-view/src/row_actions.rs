//! What can be done on a task from its row, without opening it.

use honeypot_client::api;
use honeypot_client::board::BoardTask;
use honeypot_core::ExecutionStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Launch,
    Resume,
    Pause,
    /// Failed or cancelled: a new run.
    Relaunch,
    /// Puts a finished task away; its history is kept.
    Close,
    Reopen,
    Delete,
}

/// In the order they are shown, deletion last. Stopping a run is left to the page of the task,
/// which says what would stop.
pub fn row_actions(task: &BoardTask) -> Vec<RowAction> {
    if task.closed_at.is_some() {
        return vec![RowAction::Reopen, RowAction::Delete];
    }
    let Some(status) = task.status.filter(|_| task.latest_execution.is_some()) else {
        return vec![RowAction::Launch, RowAction::Delete];
    };
    let mut actions = match status {
        ExecutionStatus::Running
        | ExecutionStatus::WaitingAnswer
        | ExecutionStatus::WaitingReview => vec![RowAction::Pause],
        ExecutionStatus::Paused | ExecutionStatus::PausedQuota | ExecutionStatus::Interrupted => {
            vec![RowAction::Resume]
        }
        ExecutionStatus::Failed | ExecutionStatus::Cancelled => vec![RowAction::Relaunch],
        ExecutionStatus::Queued | ExecutionStatus::Succeeded => Vec::new(),
    };
    if api::is_final(status) {
        actions.extend([RowAction::Close, RowAction::Delete]);
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::*;

    fn started(status: ExecutionStatus) -> BoardTask {
        let board = MockClient::new().board().unwrap();
        let mut task = board
            .into_iter()
            .find(|t| t.latest_execution.is_some())
            .unwrap();
        task.status = Some(status);
        task.closed_at = None;
        task
    }

    #[test]
    fn a_running_task_is_paused_but_neither_closed_nor_deleted() {
        let task = started(ExecutionStatus::Running);
        assert_eq!(row_actions(&task), [RowAction::Pause]);
    }

    #[test]
    fn a_finished_task_is_closed_or_deleted() {
        let task = started(ExecutionStatus::Succeeded);
        assert_eq!(row_actions(&task), [RowAction::Close, RowAction::Delete]);
        let task = started(ExecutionStatus::Failed);
        assert_eq!(row_actions(&task)[0], RowAction::Relaunch);
    }

    #[test]
    fn a_closed_task_is_reopened_or_deleted() {
        let mut task = started(ExecutionStatus::Succeeded);
        task.closed_at = Some(task.updated_at);
        assert_eq!(row_actions(&task), [RowAction::Reopen, RowAction::Delete]);
    }

    #[test]
    fn a_task_never_started_is_launched_or_deleted() {
        let mut task = started(ExecutionStatus::Queued);
        assert_eq!(row_actions(&task), []);
        (task.status, task.latest_execution) = (None, None);
        assert_eq!(row_actions(&task), [RowAction::Launch, RowAction::Delete]);
    }
}
