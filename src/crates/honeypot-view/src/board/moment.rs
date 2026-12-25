//! The hour a card of the task list gives, when it is the open one.

use honeypot_core::KanbanColumn;
use honeypot_i18n::trf;

use super::scene::{at_words, days_before};
use super::{Group, Row, Scene, is_held_by_you};
use crate::viewmodel;

/// "since 10:24", "since yesterday, 18:12" for a task that waits for the human; "Finished
/// yesterday at 19:02" for one that is over.
pub fn moment(row: &Row, scene: &Scene<'_>) -> Option<String> {
    let task = &row.task;
    if matches!(row.group, Group::DoneToday | Group::DoneEarlier) {
        if task.column == KanbanColumn::Cancelled {
            return None;
        }
        let when = at_words(task.updated_at, scene.now);
        return Some(trf("ui.thread.list.finished", &[("when", when)]));
    }
    let decision = row.decision.as_ref().filter(|_| is_held_by_you(row))?;
    let at = scene.now - jiff::SignedDuration::from_mins(i64::from(decision.minutes_ago));
    let time = [("time", viewmodel::local_clock(at))];
    let when = match days_before(at, scene.now) {
        0 => return Some(trf("ui.since.from.today", &time)),
        1 => trf("ui.since.yesterday", &time),
        _ => at_words(at, scene.now),
    };
    Some(trf("ui.thread.list.since", &[("when", when)]))
}
