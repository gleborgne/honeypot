//! What can be done on a task from its row, without opening it.

use crate::board::{Group, Row, at_work};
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
    /// Puts a task aside: it waits for the human, or it is over.
    Snooze,
    Unsnooze,
    /// Keeps the task right after those that wait for the human.
    Pin,
    Unpin,
    Delete,
}

/// Putting the task aside, or taking it back: what its group allows.
pub fn aside_action(row: &Row) -> Option<RowAction> {
    match row.group {
        Group::YourTurn | Group::Finished => Some(RowAction::Snooze),
        Group::Snoozed => Some(RowAction::Unsnooze),
        Group::Pinned | Group::Moving | Group::Waiting | Group::Later | Group::Closed => None,
    }
}

/// How long a task can be put aside, in hours.
pub const SNOOZE_HOURS: [u32; 5] = [4, 8, 24, 48, 72];

/// Pinning the task, or no longer. A closed one is put away.
pub fn pin_action(row: &Row) -> Option<RowAction> {
    let pinned = row.task.pinned_at.is_some();
    match row.group {
        Group::Closed => None,
        _ if pinned => Some(RowAction::Unpin),
        _ => Some(RowAction::Pin),
    }
}

/// The same as [`row_actions`], with [`pin_action`] and [`aside_action`] before what ends the task.
pub fn actions_of_row(row: &Row) -> Vec<RowAction> {
    let mut actions = row_actions(&row.task);
    let ends = |action: &RowAction| matches!(action, RowAction::Close | RowAction::Delete);
    let at = actions.iter().position(ends).unwrap_or(actions.len());
    actions.splice(at..at, pin_action(row).into_iter().chain(aside_action(row)));
    actions
}

/// In the order they are shown, deletion last. No state of a task holds closing or deleting back.
pub fn row_actions(task: &BoardTask) -> Vec<RowAction> {
    if task.closed_at.is_some() {
        let start = if task.latest_execution.is_some() {
            RowAction::Relaunch
        } else {
            RowAction::Launch
        };
        return vec![start, RowAction::Reopen, RowAction::Delete];
    }
    let Some(status) = task.status.filter(|_| task.latest_execution.is_some()) else {
        return vec![RowAction::Launch, RowAction::Close, RowAction::Delete];
    };
    let mut actions = match status {
        // Nobody works: there is nothing to pause.
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview if at_work(task) == 0 => {
            Vec::new()
        }
        ExecutionStatus::Running
        | ExecutionStatus::WaitingAnswer
        | ExecutionStatus::WaitingReview => vec![RowAction::Pause],
        ExecutionStatus::Paused | ExecutionStatus::PausedQuota | ExecutionStatus::Interrupted => {
            vec![RowAction::Resume]
        }
        ExecutionStatus::Failed | ExecutionStatus::Cancelled => vec![RowAction::Relaunch],
        ExecutionStatus::Queued | ExecutionStatus::Succeeded => Vec::new(),
    };
    // Whatever its state: both ask first when something runs or waits ([`ends_work`]).
    actions.extend([RowAction::Close, RowAction::Delete]);
    actions
}

/// Closing the task stops someone, or drops what waits for the human: it is asked first.
pub fn ends_work(task: &BoardTask) -> bool {
    let live = task.status.is_some_and(|status| !api::is_final(status));
    task.closed_at.is_none() && (live || task.agents > 0)
}

/// Why no agent can be launched in a task now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchBlocker {
    /// A task it depends on is not done.
    Dependency,
}

/// `None`: an agent can be launched, also beside those already at work. The service checks the same rules, in the same order.
pub fn launch_blocker(task: &BoardTask) -> Option<LaunchBlocker> {
    if task.blocked {
        Some(LaunchBlocker::Dependency)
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
    fn an_agent_is_launched_whatever_already_runs() {
        use ExecutionStatus::*;
        for status in [
            Succeeded,
            Failed,
            Cancelled,
            Interrupted,
            Queued,
            Running,
            Paused,
            PausedQuota,
            WaitingAnswer,
            WaitingReview,
        ] {
            assert_eq!(launch_blocker(&started(status)), None, "{status:?}");
        }
        let mut task = started(Succeeded);
        (task.status, task.latest_execution) = (None, None);
        assert_eq!(launch_blocker(&task), None);
        task.blocked = true;
        assert_eq!(launch_blocker(&task), Some(LaunchBlocker::Dependency));
        task.closed_at = Some(task.updated_at);
        assert_eq!(launch_blocker(&task), Some(LaunchBlocker::Dependency));
        task.blocked = false;
        assert_eq!(launch_blocker(&task), None);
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
    fn a_task_is_closed_or_deleted_in_any_state() {
        use ExecutionStatus::*;
        let task = started(Running);
        assert_eq!(
            row_actions(&task),
            [RowAction::Pause, RowAction::Close, RowAction::Delete]
        );
        for status in [
            Queued,
            Running,
            Paused,
            PausedQuota,
            WaitingAnswer,
            WaitingReview,
            Interrupted,
            Succeeded,
            Failed,
            Cancelled,
        ] {
            let task = started(status);
            let actions = row_actions(&task);
            assert!(
                actions.ends_with(&[RowAction::Close, RowAction::Delete]),
                "{status:?}"
            );
            assert_eq!(ends_work(&task), !api::is_final(status), "{status:?}");
        }
    }

    #[test]
    fn a_task_that_only_waits_for_the_human_has_nothing_to_pause() {
        for status in [
            ExecutionStatus::WaitingReview,
            ExecutionStatus::WaitingAnswer,
        ] {
            let mut task = started(status);
            task.glance.agents.clear();
            assert_eq!(row_actions(&task), [RowAction::Close, RowAction::Delete]);
            // Someone works beside: pausing means something.
            task.agents = 1;
            task.glance = Default::default();
            assert_eq!(row_actions(&task)[0], RowAction::Pause);
        }
    }

    #[test]
    fn a_finished_task_is_closed_or_deleted() {
        let task = started(ExecutionStatus::Succeeded);
        assert_eq!(row_actions(&task), [RowAction::Close, RowAction::Delete]);
        let task = started(ExecutionStatus::Failed);
        assert_eq!(row_actions(&task)[0], RowAction::Relaunch);
    }

    #[test]
    fn a_finished_task_whose_agent_works_again_asks_before_it_closes() {
        let mut task = started(ExecutionStatus::Succeeded);
        assert!(!ends_work(&task));
        task.agents = 1;
        assert!(ends_work(&task));
    }

    #[test]
    fn a_task_that_waits_for_the_human_or_is_over_is_put_aside() {
        let client = MockClient::new();
        let (cards, inbox) = (client.kanban().unwrap(), client.inbox().unwrap());
        let now = jiff::Timestamp::now();
        let board = |tasks: &[BoardTask]| crate::board::board(tasks, &cards, &inbox, None, now);
        let mut tasks = client.board().unwrap();
        let before = board(&tasks);
        for group in Group::ALL {
            let expected = match group {
                Group::YourTurn | Group::Finished => Some(RowAction::Snooze),
                _ => None,
            };
            let actions = before.rows(group).iter().map(aside_action);
            assert!(actions.into_iter().all(|a| a == expected), "{group:?}");
        }
        let finished = before.finished[0].task.id.clone();
        let task = tasks.iter_mut().find(|t| t.id == finished).unwrap();
        task.snoozed_at = Some(now);
        let after = board(&tasks);
        assert_eq!(
            actions_of_row(&after.snoozed[0]),
            [
                RowAction::Pin,
                RowAction::Unsnooze,
                RowAction::Close,
                RowAction::Delete
            ]
        );
    }

    #[test]
    fn a_closed_task_can_launch_directly() {
        let mut task = started(ExecutionStatus::Succeeded);
        task.closed_at = Some(task.updated_at);
        assert_eq!(
            row_actions(&task),
            [RowAction::Relaunch, RowAction::Reopen, RowAction::Delete]
        );
        task.latest_execution = None;
        assert_eq!(row_actions(&task)[0], RowAction::Launch);
    }

    #[test]
    fn a_task_never_started_is_launched_or_deleted() {
        let mut task = started(ExecutionStatus::Queued);
        (task.status, task.latest_execution) = (None, None);
        assert_eq!(
            row_actions(&task),
            [RowAction::Launch, RowAction::Close, RowAction::Delete]
        );
        assert!(!ends_work(&task), "nothing to stop: it closes at once");
    }
}
