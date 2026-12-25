//! What the pointer shows over a card, and what stays when it is pinned: one line for each
//! agent, the points, and the last facts.

use honeypot_core::AgentRunStatus;
use honeypot_core::projection::{FactKind, GlanceAgent, WaitReason};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::action::{action_words, is_quoted};
use super::results::{fact_text, tests_note, tests_text};
use super::scene::{agent_name, at_words, days_before, is_working, span_words};
use super::{Measure, Row, Say, SayKind, Scene, is_held_by_you, linked_text, measure, sentence};
use crate::viewmodel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLine {
    /// "Dev", drawn stronger.
    pub name: String,
    /// "Dev runs the tests", "Supervisor waits for Dev": `name`, then the rest.
    pub text: String,
    /// "2 min"; `None` under one minute, or when it is not known.
    pub since: Option<String>,
    /// It works now: the sign beside it may turn.
    pub working: bool,
}

impl AgentLine {
    /// What comes after the name: " runs the tests", ": Count the screens".
    pub fn after_name(&self) -> &str {
        self.text.strip_prefix(&self.name).unwrap_or(&self.text)
    }
}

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
    pub title: String,
    /// "Honeypot · 35 min".
    pub place: String,
    /// For the pinned one only: over a card, the sentence and the bar are already on it.
    pub say: Say,
    pub measure: Option<Measure>,
    /// The last words of the agent, when the sentence is something else.
    pub quote: Option<Say>,
    /// "In progress: screen reader".
    pub current: Option<Led>,
    /// "To decide: keep the old shortcut?", when the work goes on meanwhile.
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
    let quote = super::sentence::said(glance, works, scene.now);
    let current = glance.plans.first().and_then(|plan| plan.current.as_ref());
    let current = current.map(|text| text.trim()).filter(|t| !t.is_empty());
    let asked = row.decision.as_ref().filter(|_| !is_held_by_you(row));
    Preview {
        title: task.title.clone(),
        place: viewmodel::join_meta([linked_text(task), row.when.clone()]),
        measure: measure(row),
        quote: quote.filter(|_| say.kind != SayKind::Said),
        say,
        current: current.map(|what| Led {
            lead: trf("ui.glance.current", &[("what", String::new())])
                .trim_end()
                .to_owned(),
            text: what.to_owned(),
        }),
        to_decide: asked
            .map(|decision| Led::new("ui.glance.to_decide_lead", super::decision_text(decision))),
        points: points_text(row),
        agents: glance
            .agents
            .iter()
            .map(|agent| agent_line(agent, &glance.agents, scene.now))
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
            let text = p.text.trim().trim_end_matches([' ', ':']);
            super::sentence::full_stop(&format!("{}. {text}", p.number))
        })
        .collect();
    let left = (points.todo as usize).saturating_sub(points.next.len());
    if left > 0 {
        named.push(trn("ui.board.ask.others", left));
    }
    Some(Led::new("ui.glance.points.lead", named.join(" ")))
}

// ---------------------------------------------------------------- the agents

fn agent_line(agent: &GlanceAgent, all: &[GlanceAgent], now: Timestamp) -> AgentLine {
    let who = agent_name(agent.label.as_deref(), &agent.id);
    let working = is_working(agent);
    let action = agent.action.as_ref().filter(|_| working);
    let does = action.and_then(|action| Some((action_words(action)?, is_quoted(action))));
    let since = action
        .filter(|_| does.is_some())
        .map(|a| a.started_at)
        .or(agent.since);
    let say = |key: &str, what: String| trf(key, &[("who", who.clone()), ("what", what)]);
    let text = match does {
        Some((act, true)) => say("ui.glance.agent.own_words", act),
        Some((act, false)) => say("ui.glance.agent.does", lower_first(&act)),
        None if working => say("ui.glance.agent.does", tr("ui.glance.agent.working")),
        None => say("ui.glance.agent.does", waiting_words(agent, all)),
    };
    AgentLine {
        name: who,
        text,
        since: since.and_then(|at| span_words(at, now)),
        working,
    }
}

/// "waits for Dev", "waits for your answer".
fn waiting_words(agent: &GlanceAgent, all: &[GlanceAgent]) -> String {
    let key = match (agent.wait, agent.status) {
        (Some(WaitReason::Human), _) => "ui.glance.agent.wait.human",
        (Some(WaitReason::Permission), _) => "ui.glance.agent.wait.permission",
        (Some(WaitReason::Message), _) | (None, AgentRunStatus::WaitingMessage) => {
            "ui.glance.agent.wait.message"
        }
        (Some(WaitReason::SignIn), _) | (None, AgentRunStatus::WaitingSignIn) => {
            "ui.glance.agent.wait.sign_in"
        }
        (Some(WaitReason::Slot), _) | (None, AgentRunStatus::Queued) => "ui.glance.agent.wait.slot",
        (Some(WaitReason::Quota), _) => "ui.glance.agent.wait.quota",
        (Some(WaitReason::Paused), _) => "ui.glance.agent.wait.paused",
        (Some(WaitReason::Children), _) | (None, AgentRunStatus::Asleep) => {
            let names = agent.wait_for.iter().map(|id| {
                let known = all.iter().find(|a| &a.id == id);
                agent_name(known.and_then(|a| a.label.as_deref()), id)
            });
            let names: Vec<String> = names.collect();
            match viewmodel::first_names(&names) {
                Some(names) => return trf("ui.glance.agent.wait.named", &[("names", names)]),
                None => "ui.glance.agent.wait.children",
            }
        }
        (None, AgentRunStatus::Succeeded) => "ui.glance.agent.done",
        (None, AgentRunStatus::Failed) => "ui.glance.agent.failed",
        (None, AgentRunStatus::Running) => "ui.glance.agent.working",
    };
    tr(key)
}

/// The words of the app start like a sentence; after a name they go on.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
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
            note: tests.and_then(tests_note),
            document: match &fact.kind {
                FactKind::DocumentPublished { name, .. } => Some(name.clone()),
                _ => None,
            },
        })
    });
    lines.collect()
}
