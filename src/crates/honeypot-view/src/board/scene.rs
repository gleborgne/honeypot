//! What the words of a task are made from, and who works on it now.

use honeypot_client::board::{BoardTask, spoken};
use honeypot_client::{Decision, DecisionBody, Links, TaskCard};
use honeypot_core::projection::{GlanceAgent, TaskGlance, WaitReason};
use honeypot_core::{AgentRunStatus, ExecutionStatus, KanbanColumn, TaskId};
use honeypot_i18n::trf;
use jiff::Timestamp;

use super::groups::{Turn, board_by};
use super::{Board, Group, Row};
use crate::agent_review::is_reviewing;
use crate::viewmodel;

/// The last answer of the service, and its hour. When the service is cut, `now` stays the hour
/// of that answer: "2 min ago" must not grow while nobody knows anything new.
#[derive(Debug, Clone, Copy)]
pub struct Scene<'a> {
    pub tasks: &'a [BoardTask],
    pub cards: &'a [TaskCard],
    pub inbox: &'a [Decision],
    pub now: Timestamp,
}

impl<'a> Scene<'a> {
    /// The groups of these screens: a task is "your turn" when nothing goes on without the
    /// human. One that asks something while its agents work stays with the moving ones, its
    /// request in [`Row::decision`].
    pub fn board(&self, only: Option<&Links>) -> Board {
        board_by(self, Turn::Held, only)
    }

    /// The open task stays visible even when the sidebar filters it out.
    pub fn row(&self, id: &TaskId) -> Option<Row> {
        let task = self.tasks.iter().find(|task| task.id == *id)?;
        let card = self.cards.iter().find(|card| card.id == *id);
        let asked: Vec<_> = self.inbox.iter().filter(|d| d.task == *id).collect();
        Some(super::row::row(task, self, Turn::Held, card, &asked))
    }

    /// The concierge looks for the answer before the human is asked.
    pub(super) fn concierge_looks(&self, task: &BoardTask) -> bool {
        let mut asked = self.inbox.iter().filter(|d| d.task == task.id);
        asked.any(|d| d.concierge_until.is_some_and(|until| until > self.now))
    }

    /// The alert to show first on a task: the one the card can hide.
    pub fn alert(&self, task: &BoardTask) -> Option<&'a Decision> {
        self.alerts(task).into_iter().next()
    }

    /// The stall alerts of a task, the one that says it goes in circles first.
    pub(super) fn alerts(&self, task: &BoardTask) -> Vec<&'a Decision> {
        let mut alerts: Vec<&Decision> = self
            .inbox
            .iter()
            .filter(|d| d.task == task.id && matches!(d.body, DecisionBody::StuckAlert { .. }))
            .collect();
        alerts.sort_by_key(|d| !is_circles(d));
        alerts
    }

    /// An agent of the task works and gets nowhere.
    pub fn goes_in_circles(&self, task: &BoardTask) -> bool {
        self.alerts(task)
            .first()
            .is_some_and(|alert| is_circles(alert))
    }
}

/// The alert that says an agent works and gets nowhere.
pub fn is_circles(decision: &Decision) -> bool {
    matches!(
        decision.body,
        DecisionBody::StuckAlert {
            rule: honeypot_client::StallRule::GoesInCircles,
            ..
        }
    )
}

/// When a task that is over ended: what was changed of it since, its title for one, is no news.
pub(super) fn over_at(task: &BoardTask) -> Timestamp {
    work_end(task).unwrap_or(task.updated_at)
}

pub(super) fn work_end(task: &BoardTask) -> Option<Timestamp> {
    // Git can settle a review before the execution itself ends. A resumed
    // conversation can also finish later than the original execution.
    task.ended_at.max(task.glance.last_agent_end)
}

/// The agent does something now: it neither sleeps nor waits.
pub(crate) fn is_working(agent: &GlanceAgent) -> bool {
    agent.status == AgentRunStatus::Running && agent.wait.is_none()
}

/// How many agents work now. An older service sends no glance: its count holds the agents that
/// wait too, so it is `None` as soon as it is not zero. The one that reviews the work counts: the
/// task goes on without the human.
fn known_workers(task: &BoardTask) -> Option<usize> {
    let reviewing = usize::from(is_reviewing(task));
    if reviewing == 0 && task.glance == TaskGlance::default() && task.agents > 0 {
        return None;
    }
    let workers = task.glance.agents.iter().filter(|a| is_working(a));
    Some(workers.count() + reviewing)
}

/// The task was over, an agent worked again since and stopped: nobody but the human says that it is
/// over again.
pub(super) fn came_back(task: &BoardTask) -> bool {
    task.closed_at.is_none() && task.glance.resumed_at.is_some() && super::is_finished(task)
}

/// The work is there and nothing is left to answer but one thing: is the task over?
pub(super) fn waits_to_be_closed(row: &Row) -> bool {
    let came_back = row.decision.is_none() && came_back(&row.task);
    row.group == Group::YourTurn && (row.landed || came_back)
}

/// Agents that work now, as far as HoneyPot knows.
pub fn at_work(task: &BoardTask) -> usize {
    known_workers(task).unwrap_or(task.agents)
}

/// More of them may work than [`at_work`] says: the service lists a few, those at work first.
pub(crate) fn maybe_more_at_work(task: &BoardTask) -> bool {
    task.glance.more_agents > 0 && task.glance.agents.iter().all(is_working)
}

/// The request of the row stops the task: nobody works meanwhile, or a step failed and its
/// agent waits for a choice. Any other request is only "1 to decide".
pub fn is_held_by_you(row: &Row) -> bool {
    let decision = row.decision.as_ref();
    super::synthesis::reading(&row.task, decision).is_none()
        && decision.is_some_and(|decision| holds(&row.task, decision))
}

/// Nothing goes on in the task without the answer to this request.
pub fn holds(task: &BoardTask, decision: &Decision) -> bool {
    matches!(decision.body, DecisionBody::StepFailure { .. }) || !somebody_works(task)
}

/// HoneyPot sees an agent at work; an older service does not tell.
pub(super) fn somebody_works(task: &BoardTask) -> bool {
    known_workers(task).unwrap_or(0) > 0
}

/// Somebody will take the work again: an agent in a queue, asleep until its children end,
/// stopped by a quota, or that only waits for an answer.
fn goes_on_alone(task: &BoardTask) -> bool {
    matches!(
        task.status,
        Some(ExecutionStatus::Queued | ExecutionStatus::PausedQuota)
    ) || task.glance.agents.iter().any(|agent| match &agent.wait {
        Some(reason) => !matches!(reason, WaitReason::Paused | WaitReason::Message),
        None => matches!(
            agent.status,
            AgentRunStatus::Queued | AgentRunStatus::Asleep | AgentRunStatus::WaitingSignIn
        ),
    })
}

/// The points to do that nobody is about to take: the task was started, is not closed, asks for
/// nothing, and no agent works or will work by itself.
pub fn forgotten_points(row: &Row) -> u32 {
    let task = &row.task;
    let started = task.status.is_some() && task.column != KanbanColumn::Cancelled;
    let forgotten = started
        && task.closed_at.is_none()
        && row.decision.is_none()
        && at_work(task) == 0
        && !goes_on_alone(task);
    if forgotten {
        task.glance.points.todo
    } else {
        0
    }
}

/// The name of an agent of the task, from its id.
pub fn agent_label(task: &BoardTask, id: &str) -> String {
    let known = task.glance.agents.iter().find(|agent| agent.id == id);
    agent_name(known.and_then(|agent| agent.label.as_deref()), id)
}

/// What the screens call an agent: its label, else words made from its id.
pub(crate) fn agent_name(label: Option<&str>, id: &str) -> String {
    match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => label.to_owned(),
        None => spoken(id),
    }
}

/// "at 10:24", "yesterday at 18:12", then the date.
pub fn at_words(at: Timestamp, now: Timestamp) -> String {
    let time = || vec![("time", viewmodel::local_clock(at))];
    match days_before(at, now) {
        0 => trf("ui.board.at", &time()),
        1 => trf("ui.time.when.yesterday", &time()),
        _ => viewmodel::relative_when(at, now, &jiff::tz::TimeZone::system()),
    }
}

/// 0 for today, 1 for yesterday, on the clock of this PC.
pub(super) fn days_before(at: Timestamp, now: Timestamp) -> i32 {
    let day = |at: Timestamp| at.to_zoned_datetime(jiff::tz::TimeZone::system()).date();
    day(now).since(day(at)).map_or(0, |span| span.get_days())
}

/// Whole minutes since then; `None` under one minute, not worth a word.
pub(crate) fn span_words(since: Timestamp, now: Timestamp) -> Option<String> {
    let seconds = viewmodel::seconds_since(since, now);
    (seconds >= 60).then(|| viewmodel::format_span(seconds))
}
