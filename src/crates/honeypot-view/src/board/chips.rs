//! The small facts under the sentence of a card, the ones that ask for something first.

use honeypot_client::board::BoardTask;
use honeypot_core::projection::{FileCount, TaskGlance};
use honeypot_i18n::{tr, trn};

use super::action::action_chip;
use super::results::tests_text;
use super::scene::maybe_more_at_work;
use super::sentence::Mood;
use super::{Group, Row, SayKind, Scene, at_work, is_held_by_you, measure};

/// Most other plans in a card; the preview has the room for all.
const OTHER_PLANS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipKind {
    /// Asked by an agent that goes on, or by a document: "1 to decide".
    ToDecide,
    PointsToDo,
    PointsToCheck,
    Action,
    Files,
    AtWork,
    /// Another plan of the task.
    Plan,
    NoPlan,
    Tests,
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub kind: ChipKind,
    pub text: String,
    pub mood: Mood,
}

/// The chips of a card, in order. None repeats `said`, the sentence above them.
pub fn chips(row: &Row, scene: &Scene<'_>, said: SayKind) -> Vec<Chip> {
    let task = &row.task;
    let glance = &task.glance;
    let mut chips = Vec::new();
    if let Some(text) = super::synthesis::warning(row) {
        chips.push(Chip {
            kind: ChipKind::Tests,
            mood: Mood::Alert,
            text,
        });
    }
    let files = glance
        .files
        .as_ref()
        .filter(|f| f.count > 0 || super::synthesis::result(task, row.decision.as_ref()).is_none());
    let mut add = |kind, text: Option<String>| {
        chips.extend(text.map(|text| Chip {
            kind,
            text,
            mood: Mood::Plain,
        }));
    };
    let finished = row.is_over();
    let points = &glance.points;
    let count = row.to_decide();
    // A held task shows its request itself, and how many others come after.
    if count > 0 && !is_held_by_you(row) {
        add(ChipKind::ToDecide, Some(trn("ui.glance.to_decide", count)));
    }
    if row.group != Group::Closed {
        // The sentence already counts the forgotten ones.
        let told = said == SayKind::Wait && super::forgotten_points(row) > 0;
        let todo = (points.todo > 0 && !told).then(|| trn("ui.glance.points.todo", points.todo));
        add(ChipKind::PointsToDo, todo);
        let check = points.to_check;
        let check = (check > 0).then(|| trn("ui.glance.points.to_check", check));
        add(ChipKind::PointsToCheck, check);
    }
    if finished {
        add(ChipKind::Files, files_text(files));
        let tests = glance.tests.as_ref().filter(|t| t.changes_since == 0);
        add(ChipKind::Tests, tests.map(tests_text));
        add(ChipKind::Document, document(task));
        return chips;
    }
    if said != SayKind::Action {
        let action = glance.action.as_ref();
        add(
            ChipKind::Action,
            action.and_then(|action| action_chip(action, scene.now)),
        );
    }
    let working = at_work(task);
    let measure = measure(row);
    // Why there is no bar, as long as no file shows that the work goes on. An older service does
    // not tell the plans apart: it is no proof that there is none.
    let told = *glance != TaskGlance::default() && working > 0;
    if measure.is_none() && told && glance.files.as_ref().is_none_or(|files| files.count == 0) {
        add(ChipKind::NoPlan, Some(tr("ui.glance.no_plan")));
    }
    add(ChipKind::Files, files_text(files));
    let several = (working >= 2).then(|| match maybe_more_at_work(task) {
        true => trn("ui.glance.at_work_least", working),
        false => trn("ui.glance.at_work", working),
    });
    add(ChipKind::AtWork, several);
    for other in measure.into_iter().flat_map(|m| m.others).take(OTHER_PLANS) {
        add(ChipKind::Plan, Some(other));
    }
    chips
}

/// "9 files"; "at least 6 files" when Git did not count them; "No file changed" only when it did.
pub(crate) fn files_text(files: Option<&FileCount>) -> Option<String> {
    let files = files?;
    match (files.count, files.exact) {
        (0, true) => Some(tr("ui.glance.files.none")),
        (0, false) => None,
        (count, true) => Some(trn("ui.glance.files.count", count)),
        (count, false) => Some(trn("ui.glance.files.at_least", count)),
    }
}

/// The document published last.
fn document(task: &BoardTask) -> Option<String> {
    let last = task.document_names.iter().max_by_key(|d| d.published_at)?;
    let title = match last.title.trim() {
        "" => &last.name,
        title => title,
    };
    Some(title.to_owned())
}
