//! What the pointer shows over a card, and what stays when it is pinned: one line for each
//! agent, the points, and the last facts.

use honeypot_core::projection::FactKind;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::agent_words::{AgentLine, agent_line};
use super::results::{fact_text, tests_note, tests_text};
use super::scene::{at_words, days_before};
use super::{Measure, Row, Say, SayKind, Scene, is_held_by_you, linked_text, measure, sentence};
use crate::thread::excerpt;
use crate::viewmodel;

/// What a line of the timeline is about: its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactSign {
    TestsPassed,
    TestsFailed,
    /// A point handled, or a step done.
    Done,
    Document,
}

/// A few words after the ones that name their subject, drawn stronger: "To decide:".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Led {
    pub lead: String,
    pub text: String,
}

impl Led {
    fn new(key: &str, text: String) -> Self {
        Self {
            lead: tr(key),
            text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactLine {
    pub sign: FactSign,
    /// "10:24", with the day when it is not today.
    pub when: String,
    /// "212 tests passed", "Point 14 handled", the title of a document.
    pub text: String,
    /// Whether the last tests still hold: "3 changes since", "after the last change".
    pub note: Option<String>,
    /// The name of the document, to open it.
    pub document: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub warning: Option<String>,
    pub parallel: Option<String>,
    pub request: Option<honeypot_core::RequestId>,
    pub sources: Vec<super::synthesis::Block>,
    pub title: String,
    /// "Honeypot · 35 min".
    pub place: String,
    /// For the pinned one only: over a card, the sentence and the bar are already on it.
    pub say: Say,
    pub measure: Option<Measure>,
    /// The last words of the agent, or its report, when the sentence is something else.
    pub quote: Option<Say>,
    /// "In progress: screen reader".
    pub current: Option<Led>,
    /// "To decide: keep the old shortcut?", when the work goes on meanwhile. Else the first
    /// question of a document.
    pub to_decide: Option<Led>,
    /// "Points to do: 13. … 15. …".
    pub points: Option<Led>,
    pub agents: Vec<AgentLine>,
    /// "and 3 others".
    pub more_agents: Option<String>,
    /// Latest first.
    pub facts: Vec<FactLine>,
}

pub fn preview(row: &Row, scene: &Scene<'_>) -> Preview {
    let task = &row.task;
    let glance = &task.glance;
    let say = sentence(row, scene);
    let works = super::at_work(task) > 0;
    let quote = super::sentence::last_words(task, works, scene.now);
    let current = glance
        .plans
        .first()
        .filter(|_| !row.landed)
        .and_then(|plan| plan.current.as_ref());
    let current = current.map(|text| text.trim()).filter(|t| !t.is_empty());
    let asked = row.decision.as_ref().filter(|_| !is_held_by_you(row));
    Preview {
        title: task.title.clone(),
        warning: super::synthesis::warning(row),
        parallel: super::synthesis::parallel(row),
        request: row.decision.as_ref().map(|d| d.id.clone()),
        sources: super::synthesis::sources(task, row.decision.as_ref()),
        place: viewmodel::join_meta([
            linked_text(task),
            task.branches.join(", "),
            row.when.clone(),
        ]),
        measure: measure(row),
        quote: quote.filter(|q| say.kind != SayKind::Said && !say.text.contains(&q.text)),
        say,
        current: current.map(|what| Led {
            lead: trf("ui.glance.current", &[("what", String::new())])
                .trim_end()
                .to_owned(),
            text: what.to_owned(),
        }),
        to_decide: asked
            .map(super::decision_text)
            .or_else(|| glance.questions.first.as_deref().map(excerpt))
            .map(|text| Led::new("ui.glance.to_decide_lead", text)),
        points: points_text(row),
        agents: glance
            .agents
            .iter()
            .map(|agent| agent_line(agent, row, scene))
            .collect(),
        more_agents: (glance.more_agents > 0)
            .then(|| trn("ui.board.ask.others", glance.more_agents)),
        facts: facts(row, scene.now),
    }
}

/// The first points to do, by their number.
fn points_text(row: &Row) -> Option<Led> {
    let points = &row.task.glance.points;
    if points.next.is_empty() {
        return None;
    }
    let mut named: Vec<String> = points
        .next
        .iter()
        .map(|p| {
            // The first line of a longer point may announce the next ones.
            let text = excerpt(&p.text);
            let text = text.trim_end_matches([' ', ':']);
            super::sentence::full_stop(&format!("{}. {text}", p.number))
        })
        .collect();
    let left = (points.todo as usize).saturating_sub(points.next.len());
    if left > 0 {
        named.push(trn("ui.board.ask.others", left));
    }
    Some(Led::new("ui.glance.points.lead", named.join(" ")))
}

// ---------------------------------------------------------------- the last facts

fn facts(row: &Row, now: Timestamp) -> Vec<FactLine> {
    let glance = &row.task.glance;
    let is_test = |kind: &FactKind| {
        matches!(
            kind,
            FactKind::TestsPassed { .. } | FactKind::TestsFailed { .. }
        )
    };
    let last_test = glance.facts.iter().position(|fact| is_test(&fact.kind));
    let lines = glance.facts.iter().enumerate().filter_map(|(ix, fact)| {
        // The last tests also say whether they still hold.
        let tests = glance.tests.as_ref();
        let tests = tests.filter(|t| Some(ix) == last_test && t.at == fact.at);
        Some(FactLine {
            sign: match &fact.kind {
                FactKind::TestsPassed { .. } => FactSign::TestsPassed,
                FactKind::TestsFailed { .. } => FactSign::TestsFailed,
                FactKind::DocumentPublished { .. } => FactSign::Document,
                _ => FactSign::Done,
            },
            when: match days_before(fact.at, now) {
                0 => viewmodel::local_clock(fact.at),
                _ => at_words(fact.at, now),
            },
            text: match tests {
                Some(tests) => tests_text(tests),
                None => fact_text(&fact.kind)?,
            },
            note: tests.and_then(|tests| tests_note(tests, glance.files)),
            document: match &fact.kind {
                FactKind::DocumentPublished { name, .. } => Some(name.clone()),
                _ => None,
            },
        })
    });
    lines.collect()
}
