//! The head of a task: where it stands beside its count, and the title of what it asks.

use honeypot_core::{ExecutionStatus, KanbanColumn};
use honeypot_i18n::{tr, trf};

use super::scene::at_words;
use super::sentence::Mood;
use super::{Group, Row, Scene, is_held_by_you};

/// The title of the card of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestHead {
    /// "Your turn", or "To decide" when the work goes on.
    pub title: String,
    /// "Nothing moves without your answer", or "Does not hold up the work".
    pub detail: String,
    /// `Yours` (amber) or `Plain`.
    pub mood: Mood,
}

/// `None`: the task asks for nothing.
pub fn request_head(row: &Row) -> Option<RequestHead> {
    row.decision.as_ref()?;
    let (title, detail, mood) = if is_held_by_you(row) {
        (
            "ui.board.group.your_turn",
            "ui.glance.head.held",
            Mood::Yours,
        )
    } else {
        (
            "ui.glance.head.decide",
            "ui.glance.head.goes_on",
            Mood::Plain,
        )
    };
    Some(RequestHead {
        title: tr(title),
        detail: tr(detail),
        mood,
    })
}

/// Beside "3 of 6 done". With a capital it stands alone: "Waits for your answer", "Finished",
/// "Screen reader in progress". Else it goes on after a comma: "stopped yesterday at 18:12".
pub fn standing(row: &Row, scene: &Scene<'_>) -> Option<String> {
    let task = &row.task;
    if is_held_by_you(row) {
        return Some(tr("ui.talk.state.asks"));
    }
    if task.column == KanbanColumn::Cancelled {
        return Some(tr("ui.board.say.cancelled"));
    }
    if row.group == Group::Closed {
        return Some(tr("ui.board.say.closed"));
    }
    if matches!(row.group, Group::DoneToday | Group::DoneEarlier) {
        return Some(tr("ui.glance.head.finished"));
    }
    if matches!(
        task.status,
        Some(ExecutionStatus::Interrupted | ExecutionStatus::Failed)
    ) {
        let when = at_words(task.updated_at, scene.now);
        return Some(trf("ui.glance.head.stopped", &[("when", when)]));
    }
    let mut plans = task.glance.plans.iter();
    let current = plans.find_map(|plan| plan.current.clone());
    let current = current.filter(|c| !c.trim().is_empty())?;
    Some(trf(
        "ui.glance.head.current",
        &[("what", current.trim().to_owned())],
    ))
}
