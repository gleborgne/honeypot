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
    // Not while an agent works again: closing would be refused, deleting would stop it.
    if api::is_final(status) && task.agents == 0 {
        actions.extend([RowAction::Close, RowAction::Delete]);
    }
    actions
}

/// Why no agent can be launched in a task now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchBlocker {
    Closed,
    /// A task it depends on is not done.
    Dependency,
    /// The human can only have one run at a time in a task.
    AlreadyRunning,
}

/// `None`: an agent can be launched. The service checks the same rules, in the same order.
pub fn launch_blocker(task: &BoardTask) -> Option<LaunchBlocker> {
    if task.closed_at.is_some() {
        Some(LaunchBlocker::Closed)
    } else if task.blocked {
        Some(LaunchBlocker::Dependency)
    } else if task.latest_execution.is_some() && !task.status.is_some_and(api::is_final) {
        Some(LaunchBlocker::AlreadyRunning)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::*;

    #[test]
    fn an_agent_is_launched_when_nothing_runs() {
        use ExecutionStatus::*;
        let blocker = |status| launch_blocker(&started(status));
        for status in [Succeeded, Failed, Cancelled, Interrupted] {
            assert_eq!(blocker(status), None, "{status:?}");
        }
        for status in [
            Queued,
            Running,
            Paused,
            PausedQuota,
            WaitingAnswer,
            WaitingReview,
        ] {
            let running = Some(LaunchBlocker::AlreadyRunning);
            assert_eq!(blocker(status), running, "{status:?}");
        }
        let mut task = started(Succeeded);
        (task.status, task.latest_execution) = (None, None);
        assert_eq!(launch_blocker(&task), None);
        task.blocked = true;
        assert_eq!(launch_blocker(&task), Some(LaunchBlocker::Dependency));
        task.closed_at = Some(task.updated_at);
        assert_eq!(launch_blocker(&task), Some(LaunchBlocker::Closed));
    }

    fn started(status: ExecutionStatus) -> BoardTask {
        let board = MockClient::new().board().unwrap();
        let mut task = board
            .into_iter()
            .find(|t| t.latest_execution.is_some())
            .unwrap();
        task.status = Some(status);
        task.agents = 0;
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
    fn a_finished_task_whose_agent_works_again_is_neither_closed_nor_deleted() {
        let mut task = started(ExecutionStatus::Succeeded);
        task.agents = 1;
        assert_eq!(row_actions(&task), []);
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
