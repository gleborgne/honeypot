//! The tasks that go on, or will, and still deserve a look: one goes in circles, asks something
//! beside its work, or has no credit left. They are taken out of "Moving without you", so that
//! this title stays true.

use honeypot_core::ExecutionStatus;
use honeypot_core::projection::WaitReason;

use super::{Board, Group, Row, Tone};

/// Something is wrong or asked in a task that does not wait for the human.
pub fn needs_watch(row: &Row) -> bool {
    if !matches!(row.group, Group::Moving | Group::Waiting) {
        return false;
    }
    let held_up = |reason: &WaitReason| matches!(reason, WaitReason::Quota | WaitReason::SignIn);
    let mut agents = row.task.glance.agents.iter();
    row.tone == Tone::Alert
        || row.to_decide() > 0
        || row.task.status == Some(ExecutionStatus::PausedQuota)
        || agents.any(|agent| agent.wait.as_ref().is_some_and(held_up))
}

impl Board {
    /// The tasks to watch, in the order of the Board.
    pub fn watched(&self) -> Vec<Row> {
        let rows = self.moving.iter().chain(&self.waiting);
        rows.filter(|row| needs_watch(row)).cloned().collect()
    }

    /// The Board without them, for a screen that shows them apart.
    pub fn without_watched(mut self) -> Self {
        self.moving.retain(|row| !needs_watch(row));
        self.waiting.retain(|row| !needs_watch(row));
        self
    }
}
