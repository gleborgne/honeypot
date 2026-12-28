//! What only the phone page shows: a shorter title, what was finished yesterday, the card "Where
//! it stands" and the agents at work, one line each. The words are those of the other screens.

use honeypot_client::{Decision, DecisionBody, StallDetails};
use honeypot_core::AgentRef;
use honeypot_i18n::{tr, trf, trn};

use super::action::{action_chip, action_words};
use super::agent_words::waiting_words;
use super::results::{last_result, tests_standing};
use super::scene::{
    agent_name, at_words, days_before, is_circles, is_working, over_at, span_words,
};
use super::{Board, Group, Row, Say, SayKind, Scene, at_work, sentence};
use crate::agent_review;
use crate::viewmodel;

/// "3 wait for you"; without any, the title of the Board.
pub fn title(board: &Board) -> String {
    match board.your_turn.len() {
        0 => board.title(),
        yours => trn("ui.board.title.yours", yours),
    }
}

/// "21:04", for a task finished yesterday.
pub fn finished_yesterday(row: &Row, scene: &Scene<'_>) -> Option<String> {
    let at = over_at(&row.task);
    let yesterday = row.group == Group::DoneEarlier && days_before(at, scene.now) == 1;
    yesterday.then(|| viewmodel::local_clock(at))
}

/// The alert that says the task goes in circles.
pub fn circles_alert<'a>(row: &Row, scene: &Scene<'a>) -> Option<&'a Decision> {
    let first = scene.alerts(&row.task).into_iter().next();
    first.filter(|alert| is_circles(alert))
}

/// Why it goes in circles, as a sentence of its own.
pub fn circles_sentence(details: &StallDetails) -> String {
    super::sentence::upper_first(&viewmodel::circles_reason(details, true))
}

/// The card "Where it stands": facts only. What a card above it already says is not repeated.
#[derive(Debug, Clone, PartialEq)]
pub struct Stands {
    pub say: Option<Say>,
    /// When it was so: "at 10:24". `None` for a task never started.
    pub when: Option<String>,
    /// "212 tests passed, 3 changes since".
    pub tests: Option<String>,
    pub tests_failed: bool,
}

pub fn stands(row: &Row, scene: &Scene<'_>) -> Stands {
    let task = &row.task;
    let glance = &task.glance;
    let say = sentence(row, scene);
    // The request and the alert have their own card: here, the last words of the agent.
    let say = match say.kind {
        SayKind::Decision | SayKind::Alert => {
            super::sentence::said(glance, at_work(task) > 0, scene.now)
        }
        _ => Some(say),
    };
    let result = last_result(glance).map(|(at, _)| at);
    let is_result = say.as_ref().is_some_and(|say| say.kind == SayKind::Result);
    let at = match &say {
        Some(say) if is_result => result,
        Some(say) => say.quoted.as_ref().map(|quoted| quoted.at),
        None => None,
    };
    let at = at.or_else(|| glance.facts.first().map(|fact| fact.at));
    let at = at.or_else(|| task.status.map(|_| task.updated_at));
    let tests = glance.tests.as_ref();
    let tests = tests.filter(|tests| !(is_result && result == Some(tests.at)));
    Stands {
        say,
        when: at.map(|at| at_words(at, scene.now)),
        tests: tests.map(|tests| tests_standing(tests, glance.files)),
        tests_failed: tests.is_some_and(|tests| !tests.passed),
    }
}

/// One agent, on one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRow {
    /// `None`: the one that reads the work of the others, whose page is the review.
    pub agent: Option<AgentRef>,
    pub name: String,
    /// "Runs the tests, 2 min", "Waits for Dev".
    pub does: String,
    pub working: bool,
    /// The alert "goes in circles" is about this one.
    pub circles: bool,
}

/// The agents that work first; empty when nobody does.
pub fn agents_at_work(row: &Row, scene: &Scene<'_>) -> Vec<AgentRow> {
    let agents = &row.task.glance.agents;
    let stuck = circles_alert(row, scene).and_then(|alert| match &alert.body {
        DecisionBody::StuckAlert { agent, .. } => agent.as_deref(),
        _ => None,
    });
    let timed = |act: String, since| match span_words(since, scene.now) {
        Some(time) => trf("ui.glance.act.chip", &[("act", act), ("time", time)]),
        None => act,
    };
    let rows = agents.iter().map(|agent| {
        let working = is_working(agent);
        let action = agent.action.as_ref().filter(|_| working);
        let action = action.filter(|action| action_words(action).is_some());
        let does = action.and_then(|action| action_chip(action, scene.now));
        let does = does.unwrap_or_else(|| {
            let state = super::sentence::upper_first(&waiting_words(agent, agents));
            match agent.since {
                Some(since) => timed(state, since),
                None => state,
            }
        });
        AgentRow {
            agent: Some(AgentRef {
                execution: agent.execution.clone(),
                agent: agent.id.clone(),
            }),
            name: agent_name(agent.label.as_deref(), &agent.id),
            does,
            working,
            circles: stuck == Some(agent.id.as_str()),
        }
    });
    let reviewer = agent_review::is_reviewing(&row.task).then(|| AgentRow {
        agent: None,
        name: agent_review::reviewer(),
        does: match &row.task.agent_review {
            Some(review) => timed(tr("ui.agent_review.agent.reads"), review.started_at),
            None => tr("ui.agent_review.agent.reads"),
        },
        working: true,
        circles: false,
    });
    let (mut rows, waiting): (Vec<_>, Vec<_>) = rows.chain(reviewer).partition(|row| row.working);
    if !rows.is_empty() {
        rows.extend(waiting);
    }
    rows
}
