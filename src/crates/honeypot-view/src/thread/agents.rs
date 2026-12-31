//! The agents of a task: their rows, grouped by worktree or as a mailbox.

use honeypot_client::TaskPlace;
use honeypot_client::board::{BoardTask, RunAgents, TaskAgent, TaskThread};
use honeypot_core::agent_review::AgentReviewState;
use honeypot_core::projection::ThreadItem;
use honeypot_core::{AgentRef, AgentRunStatus, ExecutionId, ExecutionStatus, Progress, RequestId};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::pulse::{Facts, facts};
use super::{age, one_line};
use crate::agent_review;
use crate::board::{AgentWords, upper_first};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    /// Waits for the human.
    Asks,
    Working,
    /// Waits for its own agents, or for its run to go on.
    Asleep,
    Queued,
    Done,
    Failed,
    /// Its run was stopped or cut while it worked: it did nothing wrong.
    Cut,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    pub agent: AgentRef,
    pub title: String,
    pub state: AgentState,
    /// "2 of 3 · Compares before and after"; for a finished agent, only what it left behind.
    pub line: String,
    pub age: String,
    pub worktree: Option<String>,
    /// The last thing it said in the thread.
    pub last: Option<String>,
    /// What its events show, when it is not over.
    pub facts: Facts,
    /// It works and gets nowhere: see [`tell_agents`].
    pub circles: bool,
    /// The one that reads the work of the others: see [`add_reviewer`]. Its row opens the review,
    /// not a conversation.
    pub reviewer: bool,
    /// Created by another agent for one piece of work: see [`AgentRow::is_filed`].
    pub worker: bool,
    pub(super) at: Option<Timestamp>,
}

impl AgentRow {
    /// A worker that did its work leaves the list by itself. One that failed, or that left a
    /// request without an answer, stays: the human has something to see.
    fn is_filed(&self) -> bool {
        self.worker && self.state == AgentState::Done && self.line.is_empty()
    }

    pub fn is_live(&self) -> bool {
        !matches!(
            self.state,
            AgentState::Done | AgentState::Failed | AgentState::Cut
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// Agents without a worktree of their own.
    Shared,
    Worktree(String),
    /// Every worktree where nobody works any more.
    Finished,
    /// Agents of the runs that ended before the last one.
    Earlier,
    /// Finished agents hidden locally by the human.
    Archived,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentGroup {
    pub place: Place,
    /// What the header counts: the agents, or the worktrees of [`Place::Finished`].
    pub count: usize,
    pub rows: Vec<AgentRow>,
}

impl AgentGroup {
    pub fn title(&self) -> String {
        match &self.place {
            Place::Shared => tr("ui.thread.agents.shared"),
            Place::Worktree(name) => name.clone(),
            Place::Finished => tr("ui.thread.agents.finished"),
            Place::Earlier => tr("ui.thread.agents.earlier"),
            Place::Archived => tr("ui.thread.agents.archived"),
        }
    }

    /// Folded until the human opens it.
    pub fn starts_folded(&self) -> bool {
        matches!(
            self.place,
            Place::Finished | Place::Earlier | Place::Archived
        )
    }
}

/// Separate the archive before drawing either the tree or the inbox. An agent
/// that resumes always returns to the list while it works or waits for input. The workers that
/// did their work go there too, but for those the human brought back (`kept`).
pub fn take_archived(
    groups: &mut Vec<AgentGroup>,
    archived: &std::collections::BTreeSet<AgentRef>,
    kept: &std::collections::BTreeSet<AgentRef>,
) -> Option<AgentGroup> {
    let leaves = |row: &AgentRow| {
        !row.is_live()
            && (archived.contains(&row.agent) || row.is_filed() && !kept.contains(&row.agent))
    };
    let mut rows = Vec::new();
    groups.retain_mut(|group| {
        let before = group.rows.len();
        rows.extend(group.rows.extract_if(.., |row| leaves(row)));
        if group.rows.len() != before {
            group.count = if group.place == Place::Finished {
                group
                    .rows
                    .iter()
                    .map(|row| &row.worktree)
                    .collect::<std::collections::HashSet<_>>()
                    .len()
            } else {
                group.rows.len()
            };
        }
        !group.rows.is_empty()
    });
    (!rows.is_empty()).then_some(AgentGroup {
        place: Place::Archived,
        count: rows.len(),
        rows,
    })
}

/// The agents a request of the human waits on. Not those the concierge still answers for.
fn asking(thread: &TaskThread, now: Timestamp) -> Vec<AgentRef> {
    let held = |request: &RequestId| thread.held.get(request).is_some_and(|until| *until > now);
    thread
        .entries
        .iter()
        .filter_map(|entry| match &entry.item {
            ThreadItem::Question {
                execution,
                request,
                agent: Some(agent),
                answer: None,
                withdrawn: false,
                ..
            }
            | ThreadItem::Permission {
                execution,
                request,
                agent,
                ..
            } if !held(request) => Some(AgentRef {
                execution: execution.clone(),
                agent: agent.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// It was at work when its run was stopped or cut. The service counts it as failed.
fn was_cut(run: &RunAgents, agent: &TaskAgent, thread: &TaskThread) -> bool {
    let ended = (thread.entries.iter().rev()).find_map(|entry| match &entry.item {
        ThreadItem::RunEnded {
            execution, status, ..
        } if *execution == run.execution => Some((entry.ts, *status)),
        _ => None,
    });
    ended.is_some_and(|(at, status)| {
        let stopped = matches!(
            status,
            ExecutionStatus::Interrupted | ExecutionStatus::Cancelled
        );
        stopped && agent.pulse.status_since == Some(at)
    })
}

fn agent_row(
    run: &RunAgents,
    agent: &TaskAgent,
    asks: &[AgentRef],
    thread: &TaskThread,
    now: Timestamp,
) -> AgentRow {
    let id = AgentRef {
        execution: run.execution.clone(),
        agent: agent.id.clone(),
    };
    let state = match agent.status {
        AgentRunStatus::Succeeded => AgentState::Done,
        AgentRunStatus::Failed if was_cut(run, agent, thread) => AgentState::Cut,
        AgentRunStatus::Failed => AgentState::Failed,
        _ if asks.contains(&id) => AgentState::Asks,
        AgentRunStatus::Queued => AgentState::Queued,
        AgentRunStatus::Asleep | AgentRunStatus::WaitingMessage | AgentRunStatus::WaitingSignIn => {
            AgentState::Asleep
        }
        AgentRunStatus::Running => AgentState::Working,
    };
    let steps = agent
        .progress
        .as_ref()
        .filter(|p| !p.finished)
        .map(progress_line);
    let line = match state {
        AgentState::Asleep if agent.status == AgentRunStatus::WaitingMessage => {
            tr("ui.thread.agent.waiting_message")
        }
        AgentState::Asleep if agent.status == AgentRunStatus::WaitingSignIn => {
            tr("ui.thread.agent.waiting_sign_in")
        }
        AgentState::Done => lost_requests(agent).unwrap_or_default(),
        AgentState::Failed => match lost_requests(agent) {
            Some(lost) => format!("{} · {lost}", tr("ui.thread.agent.failed")),
            None => tr("ui.thread.agent.failed"),
        },
        AgentState::Cut => match lost_requests(agent) {
            Some(lost) => format!("{} · {lost}", tr("ui.thread.agent.cut")),
            None => tr("ui.thread.agent.cut"),
        },
        AgentState::Asks => tr("ui.thread.agent.asks"),
        AgentState::Queued => tr("ui.thread.agent.queued"),
        AgentState::Asleep => steps.unwrap_or_else(|| tr("ui.thread.agent.asleep")),
        AgentState::Working => steps.unwrap_or_else(|| tr("ui.thread.agent.working")),
    };
    let last = thread
        .entries
        .iter()
        .rev()
        .find_map(|entry| match &entry.item {
            ThreadItem::AgentMessage { from, text } if *from == id => Some(one_line(text)),
            _ => None,
        });
    AgentRow {
        title: agent.title(),
        state,
        line,
        age: agent
            .last_activity_at
            .map(|at| age(at, now))
            .unwrap_or_default(),
        worktree: agent.worktree.clone(),
        last,
        facts: facts(run, agent, now),
        circles: false,
        reviewer: false,
        worker: agent.worker,
        at: agent.last_activity_at,
        agent: id,
    }
}

/// "never received 1 request of another agent".
fn lost_requests(agent: &TaskAgent) -> Option<String> {
    let lost = agent.requests.lost;
    (lost > 0).then(|| trn("ui.thread.agent.lost_requests", lost))
}

/// "2 of 3 · Compares before and after".
fn progress_line(progress: &Progress) -> String {
    let count = match progress.total {
        Some(total) if total > 0 => trf(
            "ui.thread.agent.step",
            &[
                ("n", progress.current.to_string()),
                ("total", total.to_string()),
            ],
        ),
        _ => trf(
            "ui.thread.agent.step_open",
            &[("n", progress.current.to_string())],
        ),
    };
    match progress.step.as_ref().filter(|s| !s.trim().is_empty()) {
        Some(step) => format!("{count} · {}", step.trim()),
        None => count,
    }
}

/// Those that are not over, in the order they have, then the last that ended first. What an agent
/// at work does never moves its row.
fn latest_first(rows: &mut [AgentRow]) {
    rows.sort_by_key(|row| match row.is_live() {
        true => (false, None),
        false => (true, Some(std::cmp::Reverse(row.at))),
    });
}

/// The agents as a tree: those without a worktree, then each worktree where someone works or
/// failed, then the finished ones together. In each group, the latest first; the last worktree
/// comes first too.
pub fn agent_groups(runs: &[RunAgents], thread: &TaskThread, now: Timestamp) -> Vec<AgentGroup> {
    let asks = asking(thread, now);
    // With nothing alive, the last run is the one to read.
    let any_live = runs.iter().any(|r| r.live);
    let last = runs.len().saturating_sub(1);
    let mut shared = Vec::new();
    let mut worktrees: Vec<(String, Vec<AgentRow>)> = Vec::new();
    let mut earlier = Vec::new();
    for (ix, run) in runs.iter().enumerate() {
        let current = if any_live { run.live } else { ix == last };
        for agent in &run.agents {
            let row = agent_row(run, agent, &asks, thread, now);
            match (&row.worktree, current) {
                (_, false) => earlier.push(row),
                (None, true) => shared.push(row),
                (Some(name), true) => match worktrees.iter_mut().find(|(n, _)| n == name) {
                    Some((_, rows)) => rows.push(row),
                    None => worktrees.push((name.clone(), vec![row])),
                },
            }
        }
    }
    let (busy, over): (Vec<_>, Vec<_>) = worktrees
        .into_iter()
        .partition(|(_, rows)| rows.iter().any(|row| row.state != AgentState::Done));
    let group = |place, count, mut rows: Vec<AgentRow>| {
        // The last launched first.
        rows.reverse();
        latest_first(&mut rows);
        (!rows.is_empty()).then_some(AgentGroup { place, count, rows })
    };
    let finished = over.len();
    std::iter::once(group(Place::Shared, shared.len(), shared))
        .chain(
            busy.into_iter()
                .rev()
                .map(|(name, rows)| group(Place::Worktree(name), rows.len(), rows)),
        )
        .chain([
            group(
                Place::Finished,
                finished,
                over.into_iter().flat_map(|(_, rows)| rows).collect(),
            ),
            group(Place::Earlier, earlier.len(), earlier),
        ])
        .flatten()
        .collect()
}

/// Puts the agent that reviews the work among those that did it, the latest first. The service keeps its run apart:
/// the task alone says that it reads.
pub fn add_reviewer(groups: &mut Vec<AgentGroup>, task: &BoardTask, now: Timestamp) {
    let Some(review) = agent_review::current(task) else {
        return;
    };
    let row = |execution: &ExecutionId, title: String, state: &AgentReviewState| {
        let (state, line) = match state {
            AgentReviewState::Running => (AgentState::Working, tr("ui.agent_review.agent.reads")),
            AgentReviewState::Failed { .. } => {
                (AgentState::Failed, tr("ui.agent_review.agent.failed"))
            }
            _ => (AgentState::Done, String::new()),
        };
        AgentRow {
            agent: AgentRef {
                execution: execution.clone(),
                agent: "reviewer".into(),
            },
            title,
            state,
            line,
            age: agent_review::span(review, now),
            worktree: None,
            last: None,
            facts: Facts::default(),
            circles: false,
            reviewer: true,
            worker: false,
            at: Some(review.ended_at.unwrap_or(review.started_at)),
        }
    };
    let rows: Vec<AgentRow> = match review.is_shared() {
        false => vec![row(
            &review.execution,
            agent_review::reviewer(),
            &review.state,
        )],
        true => (review.readers.iter())
            .map(|one| {
                let name = agent_review::reader_name(review, &one.execution);
                let words = std::iter::once(agent_review::reviewer()).chain(name);
                let title = words.collect::<Vec<_>>().join(", ");
                row(&one.execution, title, &one.state)
            })
            .collect(),
    };
    match groups.iter_mut().find(|g| g.place == Place::Shared) {
        Some(group) => {
            group.count += rows.len();
            // It started after the work it reads.
            group.rows.splice(0..0, rows);
            latest_first(&mut group.rows);
        }
        None => groups.insert(
            0,
            AgentGroup {
                place: Place::Shared,
                count: rows.len(),
                rows,
            },
        ),
    }
}

/// Says under each agent what it does or waits for, in the words of the preview. What is over has
/// nothing more to say, and what HoneyPot does not know keeps its line.
pub fn tell_agents(groups: &mut [AgentGroup], told: &[AgentWords]) {
    let rows = groups.iter_mut().flat_map(|group| &mut group.rows);
    for row in rows.filter(|row| row.is_live() && !row.reviewer) {
        let of_row =
            |a: &&AgentWords| a.execution == row.agent.execution && a.id == row.agent.agent;
        let found = told.iter().find(of_row);
        row.line = match found.and_then(|a| a.words.clone()) {
            Some(words) => words,
            None => upper_first(&row.line),
        };
        if let Some(found) = found {
            row.circles = found.circles;
            // Its run is alive, but it only waits: nothing turns beside it.
            row.state = match row.state {
                AgentState::Working | AgentState::Asleep if found.asks => AgentState::Asks,
                AgentState::Working if !found.working => AgentState::Asleep,
                state => state,
            };
            if let Some(since) = &found.since {
                row.age.clone_from(since);
            }
        }
    }
}

/// The same agents as a mailbox: who waits for the human, then the latest activity first.
pub fn agent_inbox(groups: &[AgentGroup]) -> Vec<AgentRow> {
    let mut rows: Vec<AgentRow> = groups.iter().flat_map(|g| g.rows.clone()).collect();
    rows.sort_by_key(|row| (row.state != AgentState::Asks, std::cmp::Reverse(row.at)));
    rows
}

pub fn find_agent<'a>(runs: &'a [RunAgents], agent: &AgentRef) -> Option<&'a TaskAgent> {
    runs.iter()
        .find(|run| run.execution == agent.execution)?
        .agents
        .iter()
        .find(|a| a.id == agent.agent)
}

/// What the human may answer to it. One that works, or is about to, has something else to say.
pub fn suggested_reply(runs: &[RunAgents], agent: &AgentRef) -> Option<String> {
    let agent = find_agent(runs, agent)?;
    let works = matches!(
        agent.status,
        AgentRunStatus::Queued | AgentRunStatus::Running
    );
    agent.pulse.suggestion.clone().filter(|_| !works)
}

/// Its short name; its id when the list of agents is not there yet.
pub fn agent_title(runs: &[RunAgents], agent: &AgentRef) -> String {
    find_agent(runs, agent).map_or_else(|| agent.agent.clone(), TaskAgent::title)
}

/// "Claude Opus": the harness and the model, as names.
pub fn harness_title(harness: &str) -> String {
    let word = |w: &str| {
        let mut chars = w.chars();
        chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect::<String>())
            .unwrap_or_default()
    };
    harness
        .split(" · ")
        .filter(|w| !w.is_empty())
        .map(word)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The folders where an agent works. An agent which is over is not in the state of git any more:
/// `worktree`, its own, finds its folder.
pub fn agent_places<'a>(
    places: &'a [TaskPlace],
    agent: &AgentRef,
    worktree: Option<&str>,
) -> Vec<&'a TaskPlace> {
    let works_in = |p: &&TaskPlace| p.git.as_ref().is_some_and(|g| g.agents.contains(agent));
    let live: Vec<_> = places.iter().filter(works_in).collect();
    if !live.is_empty() {
        return live;
    }
    let own = |p: &&TaskPlace| worktree == Some(p.name.as_str());
    places.iter().filter(own).collect()
}
