//! The mark at the start of a task in the task list: one icon shape per state, so that the color
//! is never the only signal. And the few words that say why a task waits.

use honeypot_client::DecisionBody;
use honeypot_core::KanbanColumn;
use honeypot_i18n::tr;

use crate::board::{Group, Row, Tone};
use crate::palette;
use crate::style::AppIcon;
use crate::viewmodel::{TaskState, scheduled_when};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub icon: AppIcon,
    pub color: palette::Color,
    pub look: MarkLook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkLook {
    Still,
    /// Agents are at work.
    Turning,
    /// On a disc of the color: the human is asked something.
    Disc,
}

pub fn mark(row: &Row) -> Mark {
    let still = |icon, color| Mark {
        icon,
        color,
        look: MarkLook::Still,
    };
    // The state alone: a task held by a slot is already in its own group.
    let state = TaskState::of_status(row.task.status, false);
    match row.group {
        Group::YourTurn if is_problem(row, state) => still(AppIcon::CircleAlert, palette::DANGER),
        Group::YourTurn => Mark {
            icon: AppIcon::HumanGate,
            color: palette::ACCENT,
            look: MarkLook::Disc,
        },
        Group::Moving if row.tone == Tone::Alert => still(AppIcon::CircleAlert, palette::DANGER),
        Group::Moving => Mark {
            icon: AppIcon::Spinner,
            color: palette::RUNNING,
            look: MarkLook::Turning,
        },
        Group::Waiting => {
            let icon = match state {
                TaskState::Paused | TaskState::PausedQuota => AppIcon::Pause,
                _ => AppIcon::Waiting,
            };
            still(icon, palette::TEXT_SUBTLE)
        }
        Group::Later => still(AppIcon::CircleTodo, palette::TEXT_SUBTLE),
        Group::Closed => still(AppIcon::Archive, palette::TEXT_SUBTLE),
        Group::DoneToday | Group::DoneEarlier if row.task.column == KanbanColumn::Cancelled => {
            still(AppIcon::Close, palette::TEXT_SUBTLE)
        }
        Group::DoneToday | Group::DoneEarlier => still(AppIcon::Check, palette::SUCCESS),
    }
}

fn is_problem(row: &Row, state: TaskState) -> bool {
    match &row.decision {
        Some(decision) => matches!(decision.body, DecisionBody::StepFailure { .. }),
        None => matches!(state, TaskState::Failed | TaskState::Interrupted),
    }
}

/// Why a task of [`Group::Waiting`] waits, short enough for the end of a line. The whole sentence
/// is in `Row::sentence`.
pub fn waiting_hint(row: &Row) -> String {
    match TaskState::of_status(row.task.status, true) {
        TaskState::Paused => tr("ui.board.hint.paused"),
        TaskState::PausedQuota => tr("ui.board.hint.quota"),
        TaskState::Todo if row.task.blocked => tr("ui.board.hint.after"),
        TaskState::Todo => row
            .task
            .scheduled
            .as_ref()
            .map(|planned| scheduled_when(planned.at))
            .unwrap_or_default(),
        _ => tr("ui.board.hint.slot"),
    }
}

/// Is there a progress to show? An empty bar would read as "nothing done", when it is unknown.
pub fn has_progress(row: &Row) -> bool {
    row.task.progress.as_ref().is_some_and(|p| p.total > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Board, board};
    use honeypot_client::ServiceClient;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::ExecutionStatus;
    use jiff::Timestamp;

    fn mock_board() -> Board {
        let mock = MockClient::new();
        board(
            &mock.board().unwrap(),
            &mock.kanban().unwrap(),
            &mock.inbox().unwrap(),
            None,
            Timestamp::now(),
        )
    }

    /// A row put in `group` with nothing asked.
    fn row(group: Group, status: Option<ExecutionStatus>) -> Row {
        let mut row = mock_board().moving[0].clone();
        row.group = group;
        row.decision = None;
        row.tone = Tone::Plain;
        row.task.status = status;
        row.task.column = KanbanColumn::Done;
        row
    }

    #[test]
    fn a_question_is_a_hand_and_a_failure_an_alert() {
        let asked = row(Group::YourTurn, Some(ExecutionStatus::WaitingReview));
        assert_eq!(mark(&asked).icon, AppIcon::HumanGate);
        let failed = row(Group::YourTurn, Some(ExecutionStatus::Failed));
        assert_eq!(mark(&failed).icon, AppIcon::CircleAlert);
    }

    #[test]
    fn only_a_healthy_task_at_work_turns() {
        let mut moving = row(Group::Moving, Some(ExecutionStatus::Running));
        assert_eq!(mark(&moving).look, MarkLook::Turning);
        moving.tone = Tone::Alert;
        assert_eq!(mark(&moving).look, MarkLook::Still);
    }

    #[test]
    fn a_cancelled_task_has_no_green_check() {
        let mut done = row(Group::DoneToday, Some(ExecutionStatus::Succeeded));
        assert_eq!(mark(&done).icon, AppIcon::Check);
        done.task.column = KanbanColumn::Cancelled;
        assert_eq!(mark(&done).icon, AppIcon::Close);
    }

    #[test]
    fn a_waiting_task_says_why() {
        let slot = row(Group::Waiting, Some(ExecutionStatus::Running));
        assert_eq!(waiting_hint(&slot), tr("ui.board.hint.slot"));
        let paused = row(Group::Waiting, Some(ExecutionStatus::Paused));
        assert_eq!(waiting_hint(&paused), tr("ui.board.hint.paused"));
        assert_eq!(mark(&paused).icon, AppIcon::Pause);
        for row in &mock_board().waiting {
            assert!(!waiting_hint(row).is_empty(), "{}", row.task.title);
        }
    }

    #[test]
    fn an_unknown_progress_is_not_shown() {
        let mut row = row(Group::Moving, Some(ExecutionStatus::Running));
        row.task.progress = None;
        assert!(!has_progress(&row));
    }
}
