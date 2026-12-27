//! What the human is asked for, in one word: the cards that wait are told apart at a glance.

use honeypot_client::DecisionBody;
use honeypot_core::ExecutionStatus;
use honeypot_i18n::tr;

use super::{Group, Row};

/// "Question", "Permission", "Failure". `None`: the task does not wait for the human.
pub fn kind_word(row: &Row) -> Option<String> {
    if row.group != Group::YourTurn {
        return None;
    }
    let key = match row.decision.as_ref().map(|decision| &decision.body) {
        Some(DecisionBody::Question { .. }) => "ui.board.kind.question",
        Some(DecisionBody::Permission { .. }) => "ui.board.kind.permission",
        Some(DecisionBody::PlanReview { .. }) => "ui.board.kind.plan",
        Some(DecisionBody::DiffReview { .. }) => "ui.board.kind.review",
        Some(DecisionBody::StepFailure { .. }) => "ui.board.kind.failure",
        Some(DecisionBody::TaskProposal { .. }) => "ui.board.kind.proposal",
        Some(DecisionBody::StuckAlert { .. }) => "ui.board.kind.alert",
        None => match row.task.status {
            Some(ExecutionStatus::WaitingReview) => "ui.board.kind.review",
            Some(ExecutionStatus::Failed) => "ui.board.kind.failure",
            Some(ExecutionStatus::Interrupted) => "ui.board.kind.stopped",
            _ => return None,
        },
    };
    Some(tr(key))
}
