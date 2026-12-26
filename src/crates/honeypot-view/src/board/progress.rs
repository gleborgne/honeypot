//! The part of a task that is done, and its words.

use honeypot_core::KanbanColumn;

use super::Group;
use honeypot_client::board::{BoardTask, TaskProgress};
use honeypot_i18n::{tr, trf, trn};

/// The part done and its words.
pub(super) fn progress(task: &BoardTask, group: Group) -> (f32, String) {
    match group {
        Group::DoneToday | Group::DoneEarlier | Group::Closed => {
            let key = if task.column == KanbanColumn::Cancelled {
                "ui.board.progress.cancelled"
            } else if task.status.is_none() {
                "ui.board.progress.closed"
            } else {
                "ui.board.progress.done"
            };
            let full = task.column == KanbanColumn::Done;
            (if full { 1. } else { 0. }, tr(key))
        }
        Group::Later => (0., tr("ui.board.progress.draft")),
        _ if task.status.is_none() => (0., tr("ui.board.progress.not_started")),
        _ => match task.progress.as_ref().filter(|p| p.total > 0) {
            Some(p) => (part(p), progress_text(p)),
            None => (0., tr("ui.board.progress.unknown")),
        },
    }
}

fn part(p: &TaskProgress) -> f32 {
    (p.done as f32 / p.total as f32).clamp(0., 1.)
}

/// "step 2 of 5" when a step or a plan item is being handled, else `≈ 55 %`.
pub fn progress_text(p: &TaskProgress) -> String {
    if p.current.is_some() {
        let step = (p.done + 1).min(p.total);
        return trf(
            "ui.board.progress.step",
            &[("n", step.to_string()), ("total", p.total.to_string())],
        );
    }
    trn(
        "ui.board.progress.percent",
        (part(p) * 100.).round() as usize,
    )
}
