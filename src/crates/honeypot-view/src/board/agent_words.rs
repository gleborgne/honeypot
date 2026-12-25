//! What each agent of a task does or waits for. The same words everywhere: after its name in the
//! preview ("Dev runs the tests"), alone under its name in the task page ("Runs the tests").

use honeypot_core::projection::{GlanceAgent, WaitReason};
use honeypot_core::{AgentRunStatus, ExecutionId};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use super::action::{action_words, is_quoted};
use super::scene::{agent_name, is_circles, is_working, span_words};
use super::sentence::upper_first;
use super::{Row, Scene};
use crate::viewmodel;
use honeypot_client::DecisionBody;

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
    /// It works and gets nowhere.
    pub circles: bool,
}

impl AgentLine {
    /// What comes after the name: " runs the tests", ": Count the screens".
    pub fn after_name(&self) -> &str {
        self.text.strip_prefix(&self.name).unwrap_or(&self.text)
    }
}

/// What an agent does, for a place that shows its name already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentWords {
    /// Of which run: the same agent has the same id in the next one.
    pub execution: ExecutionId,
    pub id: String,
    /// "Runs the tests", "Waits for Dev". `None`: it works, HoneyPot does not know at what.
    pub words: Option<String>,
    /// "2 min"; `None` under one minute, or when it is not known.
    pub since: Option<String>,
    /// It works now.
    pub working: bool,
    /// It waits for the human.
    pub asks: bool,
    /// It works and gets nowhere: said by the alert of the task.
    pub circles: bool,
}

/// The agents of the task HoneyPot tells about, in the order of the service.
pub fn agent_words(row: &Row, scene: &Scene<'_>) -> Vec<AgentWords> {
    let agents = &row.task.glance.agents;
    let tell = |agent: &GlanceAgent| {
        let does = does(agent, agents, scene.now);
        AgentWords {
            execution: agent.execution.clone(),
            id: agent.id.clone(),
            words: does.words.map(|(words, _)| upper_first(&words)),
            since: does.since,
            working: does.working,
            asks: !does.working
                && matches!(agent.wait, Some(WaitReason::Human | WaitReason::Permission)),
            circles: goes_in_circles(agent, row, scene),
        }
    };
    agents.iter().map(tell).collect()
}

/// The alert of the task is about this agent.
fn goes_in_circles(agent: &GlanceAgent, row: &Row, scene: &Scene<'_>) -> bool {
    let mut alerts = scene.alerts(&row.task).into_iter();
    alerts.any(|alert| match &alert.body {
        DecisionBody::StuckAlert {
            agent: Some(id), ..
        } => is_circles(alert) && *id == agent.id && alert.execution == agent.execution,
        _ => false,
    })
}

pub(crate) fn agent_line(agent: &GlanceAgent, row: &Row, scene: &Scene<'_>) -> AgentLine {
    let who = agent_name(agent.label.as_deref(), &agent.id);
    let does = does(agent, &row.task.glance.agents, scene.now);
    let say = |key: &str, what: String| trf(key, &[("who", who.clone()), ("what", what)]);
    AgentLine {
        text: match does.words {
            Some((words, true)) => say("ui.glance.agent.own_words", words),
            Some((words, false)) => say("ui.glance.agent.does", lower_first(&words)),
            None => say("ui.glance.agent.does", tr("ui.glance.agent.working")),
        },
        since: does.since,
        working: does.working,
        circles: goes_in_circles(agent, row, scene),
        name: who,
    }
}

struct Does {
    /// With whether they are the own words of the agent. `None`: it works, no more is known.
    words: Option<(String, bool)>,
    since: Option<String>,
    working: bool,
}

fn does(agent: &GlanceAgent, all: &[GlanceAgent], now: Timestamp) -> Does {
    let working = is_working(agent);
    let action = agent.action.as_ref().filter(|_| working);
    let act = action.and_then(|action| Some((action_words(action)?, is_quoted(action))));
    let since = action
        .filter(|_| act.is_some())
        .map(|a| a.started_at)
        .or(agent.since);
    Does {
        words: match act {
            None if !working => Some((waiting_words(agent, all), false)),
            act => act,
        },
        since: since.and_then(|at| span_words(at, now)),
        working,
    }
}

/// "waits for Dev", "waits for your answer".
pub(super) fn waiting_words(agent: &GlanceAgent, all: &[GlanceAgent]) -> String {
    let reason = match (agent.wait, agent.status) {
        (Some(reason), _) => reason,
        (None, AgentRunStatus::WaitingMessage) => WaitReason::Message,
        (None, AgentRunStatus::WaitingSignIn) => WaitReason::SignIn,
        (None, AgentRunStatus::Queued) => WaitReason::Slot,
        (None, AgentRunStatus::Asleep) => WaitReason::Children,
        (None, AgentRunStatus::Succeeded) => return tr("ui.glance.agent.done"),
        (None, AgentRunStatus::Failed) => return tr("ui.glance.agent.failed"),
        (None, AgentRunStatus::Running) => return tr("ui.glance.agent.working"),
    };
    let names = agent.wait_for.iter().map(|id| {
        let known = all.iter().find(|a| &a.id == id);
        agent_name(known.and_then(|a| a.label.as_deref()), id)
    });
    let names: Vec<String> = names.collect();
    wait_words(reason, viewmodel::first_names(&names))
}

/// Why an agent waits. `names`: the agents it waits for.
pub(crate) fn wait_words(reason: WaitReason, names: Option<String>) -> String {
    let key = match reason {
        WaitReason::Human => "ui.glance.agent.wait.human",
        WaitReason::Permission => "ui.glance.agent.wait.permission",
        WaitReason::Message => "ui.glance.agent.wait.message",
        WaitReason::SignIn => "ui.glance.agent.wait.sign_in",
        WaitReason::Slot => "ui.glance.agent.wait.slot",
        WaitReason::Quota => "ui.glance.agent.wait.quota",
        WaitReason::Paused => "ui.glance.agent.wait.paused",
        WaitReason::Children => match names {
            Some(names) => return trf("ui.glance.agent.wait.named", &[("names", names)]),
            None => "ui.glance.agent.wait.children",
        },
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
