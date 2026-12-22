//! What the screen of one task says: its agents grouped by worktree, its thread as blocks, the
//! work of one agent as blocks, the points of a document. Pure functions over the client data:
//! `screens/thread` only draws the result.

use honeypot_core::event::{Attachment, HumanAnswer, HumanRequestKind};
use honeypot_core::projection::{ProposalResolution, ThreadItem, TranscriptEntry, TranscriptItem};
use honeypot_core::{
    Actor, AgentRef, AgentRunStatus, ExecutionId, ExecutionStatus, ItemCounts, ItemStatus,
    PermissionDecision, PlanStatus, Progress, RequestId, TaskId,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::board::{Group, Row};
use crate::client::board::{Author, DocumentItem, RunAgents, TaskAgent, TaskThread};
use crate::i18n::{tr, trf, trn};
use crate::screens::pickers;
use crate::viewmodel::{self, ToolUse};

// ---------------------------------------------------------------- times

/// "9:14" today, "yesterday at 16:05", then the date.
pub fn stamp(at: Timestamp, now: Timestamp) -> String {
    stamp_in(at, now, &TimeZone::system())
}

fn stamp_in(at: Timestamp, now: Timestamp, tz: &TimeZone) -> String {
    let day = |t: Timestamp| t.to_zoned_datetime(tz.clone()).date();
    let local = at.to_zoned_datetime(tz.clone());
    let time = viewmodel::clock_text(local.hour(), local.minute());
    let today = day(now);
    if day(at) == today {
        return time;
    }
    if today.yesterday().is_ok_and(|d| d == day(at)) {
        return trf("ui.time.when.yesterday", &[("time", time)]).into();
    }
    viewmodel::relative_when(at, now, tz)
}

/// "4 min", "3 h", "yesterday", "5 d": how long ago, in a word.
fn age(at: Timestamp, now: Timestamp) -> String {
    let day = |t: Timestamp| t.to_zoned_datetime(TimeZone::system()).date();
    if day(now).yesterday().is_ok_and(|d| d == day(at)) {
        return tr("ui.time.yesterday").into();
    }
    viewmodel::format_span(viewmodel::seconds_since(at, now))
}

// ---------------------------------------------------------------- segments

/// One piece of a progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    Verified,
    Done,
    Asking,
    Doing,
    Todo,
    Dropped,
}

/// More pieces than this do not read as pieces: draw one bar.
const MAX_SEGMENTS: usize = 14;

/// The items of a document, the finished ones first.
pub fn item_segments(counts: &ItemCounts) -> Vec<Segment> {
    [
        (Segment::Verified, counts.verified),
        (Segment::Done, counts.done),
        (Segment::Dropped, counts.dropped),
        (Segment::Doing, counts.doing),
        (Segment::Todo, counts.todo),
    ]
    .into_iter()
    .flat_map(|(segment, n)| std::iter::repeat_n(segment, n))
    .collect()
}

/// The progress of a task in pieces; empty when nothing counts it or when there are too many.
/// The piece after the finished ones says whether the task moves or waits for the human.
pub fn task_segments(row: &Row) -> Vec<Segment> {
    let Some(progress) = row
        .task
        .progress
        .as_ref()
        .filter(|p| p.total > 0 && p.total <= MAX_SEGMENTS)
    else {
        return Vec::new();
    };
    let done = progress.done.min(progress.total);
    (0..progress.total)
        .map(|n| match (n < done, n == done, row.group) {
            (true, _, _) => Segment::Done,
            (_, true, Group::YourTurn) => Segment::Asking,
            (_, true, Group::Moving) => Segment::Doing,
            _ => Segment::Todo,
        })
        .collect()
}

/// The steps an agent announced; empty when it did not say how many.
pub fn step_segments(progress: &Progress, asks: bool) -> Vec<Segment> {
    let total = progress.total.unwrap_or(0) as usize;
    if total == 0 || total > MAX_SEGMENTS {
        return Vec::new();
    }
    let current = progress.current as usize;
    (1..=total)
        .map(|n| {
            if progress
                .steps
                .get(n - 1)
                .is_some_and(|s| s.status == PlanStatus::Completed)
                || n < current
            {
                Segment::Done
            } else if n == current {
                if asks {
                    Segment::Asking
                } else {
                    Segment::Doing
                }
            } else {
                Segment::Todo
            }
        })
        .collect()
}

/// "4 done out of 7, one question for you": what the pieces mean, under the title of a task.
pub fn task_summary(row: &Row) -> String {
    let mut parts = Vec::new();
    if let Some(p) = row.task.progress.as_ref().filter(|p| p.total > 0) {
        parts.push(match &p.current {
            Some(step) => step.clone(),
            None => trf(
                "ui.thread.done_of",
                &[("done", p.done.to_string()), ("total", p.total.to_string())],
            )
            .into(),
        });
    }
    let asked = usize::from(row.decision.is_some()) + row.more;
    if asked > 0 {
        parts.push(trn("ui.thread.asks_you", asked).into());
    }
    parts.join(", ")
}

// ---------------------------------------------------------------- the agents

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
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    pub agent: AgentRef,
    pub title: String,
    pub state: AgentState,
    /// "2 of 3 · Compares before and after"; empty for a finished agent.
    pub line: String,
    pub age: String,
    pub worktree: Option<String>,
    /// The last thing it said in the thread.
    pub last: Option<String>,
    at: Option<Timestamp>,
}

impl AgentRow {
    pub fn is_live(&self) -> bool {
        !matches!(self.state, AgentState::Done | AgentState::Failed)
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
            Place::Shared => tr("ui.thread.agents.shared").into(),
            Place::Worktree(name) => name.clone(),
            Place::Finished => tr("ui.thread.agents.finished").into(),
            Place::Earlier => tr("ui.thread.agents.earlier").into(),
        }
    }

    /// Folded until the human opens it.
    pub fn starts_folded(&self) -> bool {
        matches!(self.place, Place::Finished | Place::Earlier)
    }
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

fn agent_row(
    execution: &ExecutionId,
    agent: &TaskAgent,
    asks: &[AgentRef],
    thread: &TaskThread,
    now: Timestamp,
) -> AgentRow {
    let id = AgentRef {
        execution: execution.clone(),
        agent: agent.id.clone(),
    };
    let state = match agent.status {
        AgentRunStatus::Succeeded => AgentState::Done,
        AgentRunStatus::Failed => AgentState::Failed,
        _ if asks.contains(&id) => AgentState::Asks,
        AgentRunStatus::Queued => AgentState::Queued,
        AgentRunStatus::Asleep => AgentState::Asleep,
        AgentRunStatus::Running => AgentState::Working,
    };
    let steps = agent.progress.as_ref().map(progress_line);
    let line = match state {
        AgentState::Done => String::new(),
        AgentState::Failed => tr("ui.thread.agent.failed").into(),
        AgentState::Asks => tr("ui.thread.agent.asks").into(),
        AgentState::Queued => tr("ui.thread.agent.queued").into(),
        AgentState::Asleep => steps.unwrap_or_else(|| tr("ui.thread.agent.asleep").into()),
        AgentState::Working => steps.unwrap_or_else(|| tr("ui.thread.agent.working").into()),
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
        title: agent.title().to_owned(),
        state,
        line,
        age: agent
            .last_activity_at
            .map(|at| age(at, now))
            .unwrap_or_default(),
        worktree: agent.worktree.clone(),
        last,
        at: agent.last_activity_at,
        agent: id,
    }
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
        None => count.into(),
    }
}

/// The agents as a tree: those without a worktree, then each worktree where someone works, then
/// the finished ones together.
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
            let row = agent_row(&run.execution, agent, &asks, thread, now);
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
        .partition(|(_, rows)| rows.iter().any(AgentRow::is_live));
    let group = |place, count, rows: Vec<AgentRow>| {
        (!rows.is_empty()).then_some(AgentGroup { place, count, rows })
    };
    let finished = over.len();
    std::iter::once(group(Place::Shared, shared.len(), shared))
        .chain(
            busy.into_iter()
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

/// Its short name; its id when the list of agents is not there yet.
pub fn agent_title(runs: &[RunAgents], agent: &AgentRef) -> String {
    find_agent(runs, agent).map_or_else(|| agent.agent.clone(), |a| a.title().to_owned())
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

// ---------------------------------------------------------------- the thread

/// One block of the thread, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Something that happened: a run started, the task was closed.
    Event {
        id: String,
        text: String,
        alert: bool,
    },
    /// The description of the task, where the thread begins.
    Start {
        id: String,
        text: String,
        stamp: String,
    },
    Human {
        id: String,
        text: String,
        stamp: String,
        files: Vec<Attachment>,
        /// Whose folder holds the files.
        execution: Option<ExecutionId>,
        to: Option<AgentRef>,
        /// Read at the end of the running turn.
        waiting: bool,
    },
    Concierge {
        id: String,
        text: String,
        stamp: String,
    },
    Agent {
        id: String,
        from: AgentRef,
        text: String,
        stamp: String,
    },
    Document {
        id: String,
        name: String,
        title: String,
        summary: String,
        by: Actor,
        stamp: String,
    },
    /// Waits for the human (or for the concierge, until `held`).
    Ask {
        id: String,
        request: RequestId,
        prompt: String,
        options: Vec<String>,
        from: Option<AgentRef>,
        held: Option<String>,
    },
    Answered {
        id: String,
        prompt: String,
        answer: String,
        by: Actor,
        /// The words the concierge answered from.
        source: Option<String>,
        stamp: String,
    },
    Proposal {
        id: String,
        proposal: RequestId,
        title: String,
        resolution: ProposalResolution,
        accepted_as: Option<TaskId>,
    },
}

/// The thread as the human reads it. `description` opens it.
pub fn blocks(
    thread: &TaskThread,
    runs: &[RunAgents],
    description: &str,
    now: Timestamp,
) -> Vec<Block> {
    thread
        .entries
        .iter()
        .filter_map(|entry| {
            let id = entry.id.clone();
            let stamp = || stamp(entry.ts, now);
            let event = |text: String, alert: bool| Block::Event {
                id: id.clone(),
                text,
                alert,
            };
            Some(match &entry.item {
                ThreadItem::TaskCreated if description.trim().is_empty() => event(
                    trf("ui.thread.event.created", &[("time", stamp())]).into(),
                    false,
                ),
                ThreadItem::TaskCreated => Block::Start {
                    id,
                    text: description.trim().to_owned(),
                    stamp: stamp(),
                },
                ThreadItem::RunStarted {
                    orchestration,
                    origin,
                    ..
                } => event(
                    match origin {
                        Some(origin) => {
                            let agent = AgentRef {
                                execution: origin.execution.clone(),
                                agent: origin.agent.clone(),
                            };
                            trf(
                                "ui.thread.event.child_run",
                                &[
                                    ("agent", agent_title(runs, &agent)),
                                    ("title", origin.title.clone()),
                                    ("time", stamp()),
                                ],
                            )
                        }
                        None => trf(
                            "ui.thread.event.started",
                            &[
                                ("name", pickers::launcher_name(orchestration).to_owned()),
                                ("time", stamp()),
                            ],
                        ),
                    }
                    .into(),
                    false,
                ),
                ThreadItem::RunEnded { status, reason, .. } => {
                    let (key, alert) = match status {
                        ExecutionStatus::Succeeded => ("ui.thread.event.succeeded", false),
                        ExecutionStatus::Cancelled => ("ui.thread.event.cancelled", false),
                        ExecutionStatus::Failed => ("ui.thread.event.failed", true),
                        _ => ("ui.thread.event.interrupted", true),
                    };
                    let mut text = trf(key, &[("time", stamp())]).to_string();
                    if let Some(reason) = reason.as_ref().filter(|r| alert && !r.trim().is_empty())
                    {
                        text = format!("{text} · {}", one_line(reason));
                    }
                    event(text, alert)
                }
                ThreadItem::Message {
                    from: Actor::Concierge,
                    text,
                    ..
                } => Block::Concierge {
                    id,
                    text: text.trim().to_owned(),
                    stamp: stamp(),
                },
                ThreadItem::Message {
                    from: Actor::Agent(from),
                    text,
                    ..
                }
                | ThreadItem::AgentMessage { from, text } => Block::Agent {
                    id,
                    from: from.clone(),
                    text: text.trim().to_owned(),
                    stamp: stamp(),
                },
                ThreadItem::Message {
                    from: Actor::Human,
                    to,
                    text,
                    attachments,
                    delivered,
                } => Block::Human {
                    id,
                    text: text.trim().to_owned(),
                    stamp: stamp(),
                    files: attachments.clone(),
                    execution: to.as_ref().map(|to| to.execution.clone()),
                    to: to.clone(),
                    waiting: !delivered,
                },
                ThreadItem::Document {
                    name,
                    title,
                    summary,
                    by,
                    ..
                } => Block::Document {
                    id,
                    name: name.clone(),
                    title: title.clone(),
                    summary: summary.trim().to_owned(),
                    by: by.clone(),
                    stamp: stamp(),
                },
                ThreadItem::Question {
                    prompt,
                    ask,
                    answer: Some(answer),
                    ..
                } => Block::Answered {
                    id,
                    prompt: request_text(*ask, prompt),
                    answer: answer_text(&answer.answer),
                    by: answer.by.clone(),
                    source: answer.source.as_ref().map(|s| s.quote.trim().to_owned()),
                    stamp: self::stamp(answer.at, now),
                },
                ThreadItem::Question {
                    withdrawn: true, ..
                } => return None,
                ThreadItem::Question {
                    execution,
                    request,
                    agent,
                    ask,
                    prompt,
                    options,
                    ..
                } => Block::Ask {
                    id,
                    request: request.clone(),
                    prompt: request_text(*ask, prompt),
                    options: options.clone(),
                    from: agent.as_ref().map(|agent| AgentRef {
                        execution: execution.clone(),
                        agent: agent.clone(),
                    }),
                    held: held_until(thread, request, now),
                },
                ThreadItem::Permission {
                    execution,
                    request,
                    agent,
                    tool,
                    input,
                } => Block::Ask {
                    id,
                    request: request.clone(),
                    prompt: trf(
                        "ui.chats.permission",
                        &[(
                            "tool",
                            viewmodel::tool_use_text(&viewmodel::tool_use(tool, input)),
                        )],
                    )
                    .into(),
                    options: Vec::new(),
                    from: Some(AgentRef {
                        execution: execution.clone(),
                        agent: agent.clone(),
                    }),
                    held: held_until(thread, request, now),
                },
                ThreadItem::Proposal {
                    proposal,
                    title,
                    resolution,
                    accepted_as,
                    ..
                } => Block::Proposal {
                    id,
                    proposal: RequestId::from(proposal.as_str()),
                    title: title.clone(),
                    resolution: *resolution,
                    accepted_as: accepted_as.clone(),
                },
                ThreadItem::TaskClosed => event(
                    trf("ui.thread.event.closed", &[("time", stamp())]).into(),
                    false,
                ),
                ThreadItem::TaskReopened => event(
                    trf("ui.thread.event.reopened", &[("time", stamp())]).into(),
                    false,
                ),
            })
        })
        .collect()
}

/// "14:05": the concierge looks for the answer until then.
fn held_until(thread: &TaskThread, request: &RequestId, now: Timestamp) -> Option<String> {
    thread
        .held
        .get(request)
        .filter(|until| **until > now)
        .map(|until| viewmodel::local_clock(*until))
}

fn request_text(ask: HumanRequestKind, prompt: &str) -> String {
    let prompt = prompt.trim();
    match ask {
        HumanRequestKind::StepFailure => {
            trf("ui.board.ask.failure", &[("error", one_line(prompt))]).into()
        }
        HumanRequestKind::Review if prompt.is_empty() => tr("ui.board.say.review").into(),
        _ => prompt.to_owned(),
    }
}

fn answer_text(answer: &HumanAnswer) -> String {
    let with = |key: &str, more: &str| {
        let head = tr(key);
        match more.trim() {
            "" => head.to_string(),
            more => format!("{head} · {more}"),
        }
    };
    match answer {
        HumanAnswer::Approve { comment } => with(
            "ui.thread.answer.approve",
            comment.as_deref().unwrap_or_default(),
        ),
        HumanAnswer::Reject { feedback } => with("ui.thread.answer.reject", feedback),
        HumanAnswer::Reply { text } => text.trim().to_owned(),
        HumanAnswer::Retry => tr("ui.thread.answer.retry").into(),
        HumanAnswer::Skip => tr("ui.thread.answer.skip").into(),
        HumanAnswer::Abort => tr("ui.thread.answer.abort").into(),
    }
}

/// The first line that says something.
fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_owned()
}

// ---------------------------------------------------------------- the work of one agent

#[derive(Debug, Clone, PartialEq)]
pub struct ToolLine {
    pub tool: ToolUse,
    /// The first lines of what it gave back.
    pub output: Option<String>,
    pub failed: bool,
}

/// One block of the work of an agent, oldest first. `seq` is its place in the journal.
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// What another agent asked of it.
    Order {
        seq: u64,
        text: String,
        stamp: String,
        first: bool,
    },
    Human {
        seq: u64,
        text: String,
        images: Vec<viewmodel::ImageRef>,
        stamp: String,
        waiting: bool,
        concierge: bool,
    },
    Said {
        seq: u64,
        text: String,
        stamp: String,
    },
    /// Tool calls in a row, folded in one line.
    Tools {
        seq: u64,
        title: String,
        lines: Vec<ToolLine>,
    },
    Permission {
        seq: u64,
        request: RequestId,
        text: String,
        /// `None`: still waits.
        allowed: Option<bool>,
    },
    Error {
        seq: u64,
        text: String,
    },
}

/// The transcript of an agent, its tool calls folded.
pub fn work(entries: &[TranscriptEntry], now: Timestamp) -> Vec<Work> {
    let mut out: Vec<Work> = Vec::new();
    for entry in entries {
        let seq = entry.seq;
        let stamp = || stamp(entry.ts, now);
        match &entry.item {
            TranscriptItem::AgentMessage { text } if text.trim().is_empty() => {}
            TranscriptItem::AgentMessage { text } => out.push(Work::Said {
                seq,
                text: text.trim().to_owned(),
                stamp: stamp(),
            }),
            TranscriptItem::ToolCall {
                tool,
                input,
                output,
                is_error,
                ..
            } => {
                let line = ToolLine {
                    tool: viewmodel::tool_use(tool, input),
                    output: output.as_ref().and_then(output_text),
                    failed: *is_error,
                };
                match out.last_mut() {
                    Some(Work::Tools { lines, .. }) => lines.push(line),
                    _ => out.push(Work::Tools {
                        seq,
                        title: String::new(),
                        lines: vec![line],
                    }),
                }
            }
            TranscriptItem::HumanMessage {
                text,
                attachments,
                delivered,
                from,
                ..
            } => out.push(match from {
                Actor::Agent(_) => Work::Order {
                    seq,
                    text: text.trim().to_owned(),
                    stamp: stamp(),
                    first: !out.iter().any(|w| matches!(w, Work::Order { .. })),
                },
                from => Work::Human {
                    seq,
                    text: text.trim().to_owned(),
                    images: attachments
                        .iter()
                        .map(|a| viewmodel::ImageRef {
                            file: a.file.clone(),
                            media_type: a.media_type.clone(),
                        })
                        .collect(),
                    stamp: stamp(),
                    waiting: !delivered,
                    concierge: *from == Actor::Concierge,
                },
            }),
            TranscriptItem::Permission {
                request,
                tool,
                input,
                decision,
                ..
            } => out.push(Work::Permission {
                seq,
                request: request.clone(),
                text: trf(
                    "ui.chats.permission",
                    &[(
                        "tool",
                        viewmodel::tool_use_text(&viewmodel::tool_use(tool, input)),
                    )],
                )
                .into(),
                allowed: decision.map(|d| d != PermissionDecision::Deny),
            }),
            TranscriptItem::Error { message } => out.push(Work::Error {
                seq,
                text: message.clone(),
            }),
            TranscriptItem::TurnCompleted | TranscriptItem::SessionStarted { .. } => {}
        }
    }
    for block in &mut out {
        if let Work::Tools { title, lines, .. } = block {
            *title = tools_title(lines);
        }
    }
    out
}

/// A catalog key and the calls it counts.
type ToolKind = (&'static str, fn(&ToolUse) -> bool);

/// "Edits loader.ts" for one call, "Reads 3 files, runs 2 commands" for several.
fn tools_title(lines: &[ToolLine]) -> String {
    if let [only] = lines {
        return viewmodel::tool_use_text(&only.tool);
    }
    let kinds: [ToolKind; 5] = [
        ("ui.thread.tools.read", |t| matches!(t, ToolUse::Read(_))),
        ("ui.thread.tools.write", |t| matches!(t, ToolUse::Write(_))),
        ("ui.thread.tools.command", |t| {
            matches!(t, ToolUse::Command(_))
        }),
        ("ui.thread.tools.web", |t| matches!(t, ToolUse::Web(_))),
        ("ui.thread.tools.other", |t| {
            matches!(t, ToolUse::Other { .. })
        }),
    ];
    let text = kinds
        .iter()
        .filter_map(|(key, is)| {
            let n = lines.iter().filter(|l| is(&l.tool)).count();
            (n > 0).then(|| trn(key, n).to_string())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Lines of an output worth showing: the rest is in the raw log.
const OUTPUT_LINES: usize = 12;

/// The text of a tool result: a string, or the text parts of a list of contents.
fn output_text(output: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    fn text(value: &Value) -> String {
        match value {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts.iter().map(text).collect::<Vec<_>>().join("\n"),
            Value::Object(map) => ["text", "content", "stdout", "output"]
                .iter()
                .find_map(|key| map.get(*key))
                .map(text)
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
    let all = text(output);
    let all = all.trim_end();
    if all.trim().is_empty() {
        return None;
    }
    let mut kept: Vec<String> = all
        .lines()
        .take(OUTPUT_LINES)
        .map(|l| l.chars().take(200).collect())
        .collect();
    let more = all.lines().count().saturating_sub(OUTPUT_LINES);
    if more > 0 {
        kept.push(trn("ui.thread.tools.more_lines", more).into());
    }
    Some(kept.join("\n"))
}

// ---------------------------------------------------------------- documents

/// The points a document shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemFilter {
    #[default]
    All,
    /// Done, and nobody checked yet.
    ToVerify,
    Open,
}

impl ItemFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::ToVerify, Self::Open];

    pub fn keeps(self, status: ItemStatus) -> bool {
        match self {
            Self::All => true,
            Self::ToVerify => status == ItemStatus::Done,
            Self::Open => matches!(status, ItemStatus::Todo | ItemStatus::Doing),
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::All => "ui.thread.items.all",
            Self::ToVerify => "ui.thread.items.to_verify",
            Self::Open => "ui.thread.items.open",
        }
    }
}

/// "6 handled out of 9".
pub fn handled_text(counts: &ItemCounts) -> String {
    trf(
        "ui.thread.items.handled",
        &[
            ("done", counts.handled().to_string()),
            ("total", counts.total.to_string()),
        ],
    )
    .into()
}

/// "3 verified, 2 to verify"; empty when neither.
pub fn verified_text(counts: &ItemCounts) -> String {
    [
        ("ui.thread.items.verified_count", counts.verified),
        ("ui.thread.items.to_verify_count", counts.done),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(key, n)| trn(key, n).to_string())
    .collect::<Vec<_>>()
    .join(", ")
}

pub fn author_name(author: &Author) -> String {
    match &author.actor {
        Actor::Human => tr("ui.thread.you").into(),
        Actor::Concierge => tr("ui.thread.concierge").into(),
        Actor::Agent(agent) => author
            .label
            .clone()
            .or_else(|| author.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| agent.agent.clone()),
    }
}

/// Who did what on a point: "Verified by Lot 1, reviews", "Dropped: too small a gain".
pub fn item_note(item: &DocumentItem) -> String {
    let who = |status: ItemStatus| {
        item.log
            .iter()
            .rev()
            .find(|l| l.status == Some(status))
            .map(|l| author_name(&l.by))
    };
    let by = |key: &str, name: Option<String>| {
        name.map(|name| trf(key, &[("name", name)]).to_string())
            .unwrap_or_default()
    };
    let doer = || item.done_by.as_ref().or(item.agent.as_ref());
    match item.status {
        ItemStatus::Verified => by("ui.thread.items.by.verified", who(ItemStatus::Verified)),
        ItemStatus::Done => by("ui.thread.items.by.done", doer().map(author_name)),
        ItemStatus::Doing => by(
            "ui.thread.items.by.doing",
            item.agent.as_ref().map(author_name),
        ),
        ItemStatus::Dropped => item
            .log
            .iter()
            .rev()
            .find(|l| l.status == Some(ItemStatus::Dropped))
            .and_then(|l| l.text.clone())
            .map(|text| trf("ui.thread.items.by.dropped", &[("why", one_line(&text))]).into())
            .unwrap_or_default(),
        ItemStatus::Todo => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ServiceClient;
    use crate::client::board::BoardClient;
    use crate::client::mock::MockClient;
    use crate::client::mock::board::BIG_TASK;

    fn big() -> (MockClient, TaskId) {
        (MockClient::new(), TaskId::from(BIG_TASK))
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn a_stamp_says_the_day_only_when_it_is_not_today() {
        let tz = TimeZone::UTC;
        let now = at("2026-12-03T10:00:00Z");
        let today = stamp_in(at("2026-12-03T09:14:00Z"), now, &tz);
        let before = stamp_in(at("2026-12-02T16:05:00Z"), now, &tz);
        assert!(before.len() > today.len());
        assert!(before.contains(&viewmodel::clock_text(16, 5)), "{before}");
        assert_eq!(today, viewmodel::clock_text(9, 14));
    }

    #[test]
    fn agents_group_by_worktree_the_finished_ones_together() {
        let (mock, task) = big();
        let runs = mock.task_agents(&task).unwrap();
        let thread = mock.thread(&task).unwrap();
        let groups = agent_groups(&runs, &thread, Timestamp::now());
        let places: Vec<&Place> = groups.iter().map(|g| &g.place).collect();
        assert_eq!(
            places,
            [
                &Place::Shared,
                &Place::Worktree("perf-2/lot-5-demarrage".into()),
                &Place::Worktree("perf-2/lot-6-cache-sessions".into()),
                &Place::Finished,
            ]
        );
        assert_eq!(groups[3].count, 4);
        assert!(groups[3].starts_folded() && !groups[0].starts_folded());
        let shown: usize = groups.iter().map(|g| g.rows.len()).sum();
        assert_eq!(shown, runs[0].agents.len());
        // The agent of the question waits for the human, and comes first in the mailbox.
        let inbox = agent_inbox(&groups);
        assert_eq!(inbox[0].agent.agent, "lot-6");
        assert_eq!(inbox[0].state, AgentState::Asks);
        assert!(inbox.windows(2).skip(1).all(|w| w[0].at >= w[1].at));
    }

    #[test]
    fn agents_of_older_runs_stay_apart() {
        let (mock, task) = big();
        let mut runs = mock.task_agents(&task).unwrap();
        let mut old = runs[0].clone();
        old.execution = ExecutionId::from("older");
        old.live = false;
        runs.insert(0, old);
        let groups = agent_groups(&runs, &TaskThread::default(), Timestamp::now());
        assert_eq!(groups.last().unwrap().place, Place::Earlier);
        assert_eq!(groups.last().unwrap().rows.len(), runs[0].agents.len());
    }

    #[test]
    fn the_thread_opens_with_the_description_and_ends_with_the_question() {
        let (mock, task) = big();
        let runs = mock.task_agents(&task).unwrap();
        let thread = mock.thread(&task).unwrap();
        let now = Timestamp::now();
        let all = blocks(&thread, &runs, "Rendre la page rapide", now);
        assert!(matches!(&all[0], Block::Start { text, .. } if text == "Rendre la page rapide"));
        assert!(
            all.iter()
                .any(|b| matches!(b, Block::Document { name, .. } if name == "audit-performance"))
        );
        let ask = all.iter().find_map(|b| match b {
            Block::Ask { from, held, .. } => Some((from.clone(), held.clone())),
            _ => None,
        });
        let (from, held) = ask.unwrap();
        assert_eq!(agent_title(&runs, &from.unwrap()), "Lot 6, écrit le code");
        assert_eq!(held, None);
        let empty = blocks(&thread, &runs, " ", now);
        assert!(matches!(&empty[0], Block::Event { .. }));
    }

    #[test]
    fn a_held_question_does_not_wait_for_the_human() {
        let (mock, task) = big();
        let runs = mock.task_agents(&task).unwrap();
        let mut thread = mock.thread(&task).unwrap();
        let now = Timestamp::now();
        let request = blocks(&thread, &runs, "", now)
            .into_iter()
            .find_map(|b| match b {
                Block::Ask { request, .. } => Some(request),
                _ => None,
            })
            .unwrap();
        thread
            .held
            .insert(request, now + jiff::SignedDuration::from_mins(2));
        let groups = agent_groups(&runs, &thread, now);
        let asks = groups
            .iter()
            .flat_map(|g| &g.rows)
            .filter(|r| r.state == AgentState::Asks);
        assert_eq!(asks.count(), 0);
        assert!(
            blocks(&thread, &runs, "", now)
                .iter()
                .any(|b| matches!(b, Block::Ask { held: Some(_), .. }))
        );
    }

    #[test]
    fn tool_calls_in_a_row_fold_in_one_block() {
        let (mock, task) = big();
        let exec = mock.task_agents(&task).unwrap()[0].execution.clone();
        let entries = mock.transcript(&exec, "lot-6").unwrap().entries;
        let all = work(&entries, Timestamp::now());
        let tools: Vec<usize> = all
            .iter()
            .filter_map(|w| match w {
                Work::Tools { lines, title, .. } => {
                    assert!(!title.is_empty());
                    Some(lines.len())
                }
                _ => None,
            })
            .collect();
        assert_eq!(tools, [3, 2]);
    }

    #[test]
    fn an_output_is_cut_and_says_so() {
        let long = (0..40)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let text = output_text(&serde_json::json!([{ "type": "text", "text": long }])).unwrap();
        assert_eq!(text.lines().count(), OUTPUT_LINES + 1);
        assert_eq!(output_text(&serde_json::json!("  ")), None);
        assert_eq!(output_text(&serde_json::json!({ "ok": true })), None);
    }

    #[test]
    fn a_document_counts_and_filters_its_points() {
        let (mock, task) = big();
        let doc = mock.document(&task, "audit-performance").unwrap();
        let counts = doc.summary.counts;
        assert_eq!(item_segments(&counts).len(), counts.total);
        let kept = |f: ItemFilter| doc.items.iter().filter(|i| f.keeps(i.status)).count();
        assert_eq!(kept(ItemFilter::ToVerify), counts.done);
        assert_eq!(kept(ItemFilter::Open), counts.todo + counts.doing);
        for item in &doc.items {
            assert_eq!(item_note(item).is_empty(), item.status == ItemStatus::Todo);
        }
    }

    #[test]
    fn the_steps_of_an_agent_read_as_segments() {
        let (mock, task) = big();
        let runs = mock.task_agents(&task).unwrap();
        let agent = AgentRef {
            execution: runs[0].execution.clone(),
            agent: "lot-6".into(),
        };
        let agent = find_agent(&runs, &agent).unwrap();
        let progress = agent.progress.as_ref().unwrap();
        assert_eq!(
            step_segments(progress, true),
            [
                Segment::Done,
                Segment::Done,
                Segment::Asking,
                Segment::Todo,
                Segment::Todo
            ]
        );
        assert_eq!(harness_title("claude · opus"), "Claude Opus");
    }
}
