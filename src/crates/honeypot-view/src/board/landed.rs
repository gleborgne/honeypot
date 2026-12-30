//! A work that is already in the main branch: nobody waits for the human to read it any more. The
//! task stays open, and its review can still be answered from the task.

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, VerdictKind};
use honeypot_core::KanbanColumn;

use super::scene::somebody_works;
use crate::agent_review::{self, Standing};

/// The branch that has the work of a task that is only to read. `None` when something else is
/// known about it: an agent works, or a reviewer asks for changes.
pub(super) fn branch(task: &BoardTask, review: Option<&Decision>) -> Option<String> {
    let branch = task.glance.landed.as_ref()?;
    let asks_changes = match review.map(|decision| &decision.body) {
        Some(DecisionBody::DiffReview { verdict, .. }) => {
            (verdict.as_ref()).is_some_and(|verdict| verdict.kind != VerdictKind::Approved)
        }
        _ => false,
    };
    let standing = agent_review::standing(task, review.map(|decision| &decision.id));
    let quiet = matches!(standing, None | Some(Standing::Clean));
    let to_read = task.column == KanbanColumn::ToReview && task.closed_at.is_none();
    (to_read && quiet && !asks_changes && !somebody_works(task)).then(|| branch.clone())
}
