//! Where the review by an agent puts the task: one phrase, the same on the cards, in the list, on
//! the phone and in the head of the task.

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::agent_review::{AgentReview, AgentReviewState};
use honeypot_core::{KanbanColumn, RequestId};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::opinion::asks_changes;
use super::{current, is_fresh, is_of_now, reviewer};
use crate::board::{Mood, agent_name, at_words, is_working, span_words};
use crate::viewmodel::{QuickReview, quick_review_of};

/// What a review by an agent adds to the state of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The task goes on without the human.
    Running,
    /// So many remarks wait for the human.
    Remarks(usize),
    /// It read the work that waits now and has nothing to say.
    Clean,
    /// It read that work and says no, without any remark.
    Changes,
    Failed,
}

/// `gate`: the reading by the human that waits ([`super::gate`]). `None`: the review changes
/// nothing to what the task says.
pub fn standing(task: &BoardTask, gate: Option<&RequestId>) -> Option<Standing> {
    let review = current(task)?;
    let fresh = is_of_now(task, review, gate);
    match review.state {
        AgentReviewState::Running => Some(Standing::Running),
        AgentReviewState::Failed { .. } => fresh.then_some(Standing::Failed),
        AgentReviewState::Done => match review.open_remarks().count() {
            0 => (fresh && review.remarks.is_empty()).then(|| match asks_changes(review) {
                true => Standing::Changes,
                false => Standing::Clean,
            }),
            open => Some(Standing::Remarks(open)),
        },
        AgentReviewState::Stopped => None,
    }
}

/// "Review in progress, Reviewer", "To review, 3 remarks from the reviewer".
pub fn phrase(standing: Standing) -> String {
    match standing {
        Standing::Running => trf("ui.agent_review.say.running", &[("who", reviewer())]),
        Standing::Remarks(open) => trn("ui.agent_review.say.remarks", open),
        Standing::Clean => tr("ui.agent_review.say.clean"),
        Standing::Changes => tr("ui.agent_review.say.changes"),
        Standing::Failed => tr("ui.agent_review.say.failed"),
    }
}

/// The phrase of a task that asks for `decision`, or that ended with remarks. `None`: the usual
/// words.
pub(crate) fn told(task: &BoardTask, decision: Option<&Decision>) -> Option<(Standing, String)> {
    let gate = match decision.map(|d| (&d.id, &d.body)) {
        Some((id, DecisionBody::DiffReview { .. })) => Some(id),
        Some(_) => return None,
        None => None,
    };
    let standing = standing(task, gate)?;
    let waits = gate.is_some() || task.column == KanbanColumn::ToReview;
    let waits = waits && !works(task);
    (standing == Standing::Running || waits).then(|| (standing, phrase(standing)))
}

/// What a card says of the reviews before the words of the agent: what blocks, where the review by
/// an agent is, or that nobody reviewed. `None`: nothing to say, or not a reading of the work.
pub fn notice(task: Option<&BoardTask>, decision: &Decision) -> Option<String> {
    let rule = quick_review_of(&decision.body)?;
    let task = task.filter(|_| rule == QuickReview::NoVerdict);
    let fresh = |task: &&BoardTask| {
        current(task).is_some_and(|review| is_fresh(review, Some(&decision.id)))
    };
    match task.filter(fresh) {
        Some(task) => standing(task, Some(&decision.id)).map(phrase),
        None => rule.notice(),
    }
}

/// An agent goes on with the work: what was said of it is not what matters now.
pub(super) fn works(task: &BoardTask) -> bool {
    task.glance.agents.iter().any(is_working)
}

pub(crate) fn is_reviewing(task: &BoardTask) -> bool {
    current(task).is_some_and(AgentReview::is_running)
}

/// The head of a task whose work was handed over: its title and what is beside it.
pub(crate) struct Head {
    pub title: String,
    pub beside: Option<String>,
    pub mood: Mood,
}

/// `None`: neither the human nor an agent reads the work now.
pub(crate) fn head(task: &BoardTask, decision: Option<&Decision>, now: Timestamp) -> Option<Head> {
    let head = |title: &str, beside, mood| Head {
        title: tr(title),
        beside,
        mood,
    };
    if let Some(review) = current(task).filter(|review| review.is_running()) {
        let since = span_words(review.started_at, now);
        let words = std::iter::once(reviewer()).chain(since);
        let beside = Some(words.collect::<Vec<_>>().join(", "));
        return Some(head("ui.agent_review.head.running", beside, Mood::Plain));
    }
    let gate = match decision {
        Some(decision) => match &decision.body {
            DecisionBody::DiffReview { .. } => Some(&decision.id),
            _ => return None,
        },
        None => None,
    };
    if works(task) {
        return None;
    }
    let standing = standing(task, gate);
    if gate.is_none() && !(standing.is_some() && task.column == KanbanColumn::ToReview) {
        return None;
    }
    let title = "ui.agent_review.head.to_read";
    if let (Some(Standing::Failed), Some(review)) = (standing, current(task)) {
        return Some(head(title, failure(review), Mood::Alert));
    }
    let worker = worker(task);
    let both = current(task)
        .is_some_and(|review| review.state == AgentReviewState::Done && is_fresh(review, gate));
    let beside = match (both, worker) {
        (true, Some(who)) => Some(trf("ui.agent_review.head.both", &[("who", who)])),
        (true, None) => Some(tr("ui.agent_review.head.reviewer_only")),
        (false, who) => ended_at(task, decision, now).map(|at| {
            let when = at_words(at, now);
            match who {
                Some(who) => trf(
                    "ui.agent_review.head.ended_by",
                    &[("who", who), ("when", when)],
                ),
                None => trf("ui.agent_review.head.ended", &[("when", when)]),
            }
        }),
    };
    Some(head(title, beside, Mood::Yours))
}

/// Why the review of a run that ended without a gate failed. The task is over and waits for
/// nothing: its head is the only place that says it.
pub(crate) fn failed_after(task: &BoardTask) -> Option<String> {
    let review = current(task).filter(|_| standing(task, None) == Some(Standing::Failed))?;
    failure(review)
}

/// "The review failed: the reviewer stopped before it gave its opinion."
pub(super) fn failure(review: &AgentReview) -> Option<String> {
    failure_of(&review.state)
}

pub(super) fn failure_of(state: &AgentReviewState) -> Option<String> {
    let AgentReviewState::Failed { reason } = state else {
        return None;
    };
    let message = match reason {
        honeypot_core::agent_review::ReviewFailure::Error { message } => message.trim().to_owned(),
        _ => String::new(),
    };
    let why = trf(reason.key(), &[("message", message)]);
    Some(trf("ui.agent_review.failed", &[("why", why)]))
}

/// The agent whose work is read: the last one that did something.
pub(super) fn worker(task: &BoardTask) -> Option<String> {
    let glance = &task.glance;
    let last = glance.agents.iter().max_by_key(|agent| agent.since);
    let last = last.map(|agent| agent_name(agent.label.as_deref(), &agent.id));
    let said = glance.said.as_ref();
    last.or_else(|| said.map(|said| agent_name(said.label.as_deref(), &said.agent)))
}

fn ended_at(task: &BoardTask, decision: Option<&Decision>, now: Timestamp) -> Option<Timestamp> {
    let since = task.glance.agents.iter().filter_map(|agent| agent.since);
    let asked = decision.map(|d| now - jiff::SignedDuration::from_mins(i64::from(d.minutes_ago)));
    since.max().or(asked)
}
