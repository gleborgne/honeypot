//! What the human is asked for, in one word: the cards that wait are told apart at a glance.

use honeypot_client::DecisionBody;
use honeypot_core::ExecutionStatus;
use honeypot_i18n::{tr, trf};

use super::{Group, Row};
use crate::style::AppIcon;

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

/// The same as an icon, in the square of a card.
pub fn kind_icon(row: &Row) -> AppIcon {
    match row.decision.as_ref().map(|decision| &decision.body) {
        Some(DecisionBody::Question { .. }) => AppIcon::Question,
        Some(DecisionBody::Permission { .. }) => AppIcon::Permission,
        Some(DecisionBody::PlanReview { .. }) => AppIcon::Plan,
        Some(DecisionBody::DiffReview { .. }) => AppIcon::InReview,
        Some(DecisionBody::StepFailure { .. }) => AppIcon::Failure,
        Some(DecisionBody::TaskProposal { .. }) => AppIcon::Proposal,
        Some(DecisionBody::StuckAlert { .. }) => AppIcon::Stuck,
        None => match row.task.status {
            Some(ExecutionStatus::WaitingReview) => AppIcon::InReview,
            Some(ExecutionStatus::Failed) => AppIcon::Failure,
            Some(ExecutionStatus::Interrupted) => AppIcon::Pause,
            _ => AppIcon::Asking,
        },
    }
}

/// "Review, waiting for 5 h": what is asked and since when, as a line of its own.
pub fn kind_since(row: &Row) -> String {
    let since = |kind: String| {
        let words = [("kind", kind), ("when", row.when.clone())];
        trf("ui.board.kind.since", &words)
    };
    match kind_word(row) {
        Some(kind) if !row.when.is_empty() => since(kind),
        Some(kind) => kind,
        None => row.when.clone(),
    }
}
