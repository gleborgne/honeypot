//! The head of a task: where it stands beside its count, and the title of what it asks.

use honeypot_core::{ExecutionStatus, KanbanColumn};
use honeypot_i18n::{tr, trf};

use super::scene::{at_words, over_at, waits_to_be_closed};
use super::sentence::{Mood, upper_first};
use super::{Group, Measure, Row, Scene, at_work, is_held_by_you, measure, sentence};
use crate::agent_review;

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
    if super::synthesis::reading(&row.task, row.decision.as_ref()).is_some() {
        return Some(RequestHead {
            title: tr("ui.report.title"),
            detail: tr("ui.report.read"),
            mood: Mood::Plain,
        });
    }
    Some(RequestHead::of(is_held_by_you(row)))
}

impl RequestHead {
    /// `held`: nothing goes on without the answer.
    pub fn of(held: bool) -> Self {
        let (title, detail, mood) = if held {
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
        Self {
            title: tr(title),
            detail: tr(detail),
            mood,
        }
    }
}

/// Beside "3 of 6 done". With a capital it stands alone: "Waits for your answer", "Finished",
/// "Screen reader in progress". Else it goes on after a comma: "stopped yesterday at 18:12".
pub fn standing(row: &Row, scene: &Scene<'_>) -> Option<String> {
    let task = &row.task;
    if row.landed || waits_to_be_closed(row) {
        return Some(row.sentence.clone());
    }
    if is_held_by_you(row) {
        return Some(tr("ui.talk.state.asks"));
    }
    if task.column == KanbanColumn::Cancelled {
        return Some(tr("ui.board.say.cancelled"));
    }
    if row.group == Group::Closed {
        return Some(tr("ui.board.say.closed"));
    }
    if row.is_over() && row.group != Group::Closed {
        return Some(tr("ui.glance.head.finished"));
    }
    let ended = match task.status {
        // The human wrote to an agent since, and it works again.
        _ if row.group == Group::Moving => None,
        Some(ExecutionStatus::Interrupted) => Some("ui.glance.head.stopped"),
        Some(ExecutionStatus::Failed) => Some("ui.glance.head.failed"),
        _ => None,
    };
    if let Some(key) = ended {
        let when = at_words(over_at(task), scene.now);
        return Some(trf(key, &[("when", when)]));
    }
    // The label belongs to the same plan as the bar, even when several are active.
    let current = task
        .glance
        .plans
        .iter()
        .find(|p| p.total > 0)?
        .current
        .as_ref();
    let current = current.filter(|c| !c.trim().is_empty())?;
    Some(trf(
        "ui.glance.head.current",
        &[("what", current.trim().to_owned())],
    ))
}

/// The bar at the top of a task: where it stands at a glance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskHead {
    /// The work in progress or the status of the task.
    pub title: String,
    pub measure: Option<Measure>,
    /// After the title: "Screen reader in progress", "stopped yesterday at 18:12".
    /// The other plans are in [`Measure::others`].
    pub beside: Option<String>,
    /// "+3 steps": the plan grew. Only for a task at work.
    pub added: Option<String>,
    /// `beside` says that something went wrong.
    pub alert: bool,
}

pub fn task_head(row: &Row, scene: &Scene<'_>) -> TaskHead {
    let measure = measure(row);
    let stands = standing(row, scene);
    let ended = matches!(
        row.task.status,
        Some(ExecutionStatus::Interrupted | ExecutionStatus::Failed)
    ) && row.group != Group::Moving;
    let state = |title: String, more: Option<String>| {
        (title, more, measure.as_ref().and_then(|m| m.fixes.clone()))
    };
    let over = row.is_over();
    let read = agent_review::head(&row.task, row.decision.as_ref(), scene.now);
    if let Some(read) = read.filter(|_| !over && !waits_to_be_closed(row)) {
        let (title, beside, added) = state(read.title, read.beside);
        return TaskHead {
            title,
            measure,
            beside,
            added,
            alert: read.mood == Mood::Alert,
        };
    }
    let failed = over
        .then(|| agent_review::failed_after(&row.task))
        .flatten();
    let (title, beside, added) = match (&measure, stands) {
        (_, Some(asks)) if is_held_by_you(row) => state(asks, stopped(row, scene)),
        (_, Some(stands)) if over || ended => state(upper_first(&stands), failed.clone()),
        // In a queue, on pause, out of quota: that comes before the count.
        _ if row.group != Group::Moving && at_work(&row.task) == 0 => {
            let say = sentence(row, scene);
            let words = match row.group {
                Group::YourTurn => row.sentence.clone(),
                _ => say.whole(),
            };
            state(first_sentence(&words), None)
        }
        (Some(measure), stands) => {
            // The squares carry the count. Keep the name of the work they describe.
            let label = row
                .task
                .glance
                .plans
                .iter()
                .find(|p| p.total > 0)
                .filter(|p| !row.landed && p.kind == honeypot_core::projection::PlanKind::Agent)
                .and_then(|p| p.owner_label.as_ref())
                .filter(|name| !name.trim().is_empty());
            match label {
                Some(name) => (name.clone(), stands, measure.added.clone()),
                None => (
                    stands.unwrap_or_else(|| tr("ui.status.running")),
                    None,
                    measure.added.clone(),
                ),
            }
        }
        (None, _) => (tr("ui.status.running"), Some(tr("ui.glance.no_plan")), None),
    };
    TaskHead {
        title,
        measure,
        beside,
        added,
        alert: failed.is_some(),
    }
}

/// "stopped yesterday at 18:12": since when nobody works, for a task that waits for the human.
fn stopped(row: &Row, scene: &Scene<'_>) -> Option<String> {
    if at_work(&row.task) > 0 {
        return None;
    }
    let agents = row.task.glance.agents.iter();
    let asked = row.decision.as_ref().map(|d| d.asked(scene.now));
    let since = agents.filter_map(|agent| agent.since).max().or(asked)?;
    let when = at_words(since, scene.now);
    Some(trf("ui.glance.head.stopped", &[("when", when)]))
}

/// The title has room for one: "The credit is used up. Try again when it is back.".
fn first_sentence(text: &str) -> String {
    let first = text.split_once(". ").map_or(text, |(first, _)| first);
    first.trim_end_matches('.').to_owned()
}
