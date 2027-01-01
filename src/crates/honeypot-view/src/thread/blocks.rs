//! The thread of a task as blocks, oldest first.

use std::collections::HashSet;

use honeypot_client::api::with_missing;
use honeypot_client::board::{RunAgents, TaskThread};
use honeypot_client::gate_words::review_words;
use honeypot_core::event::{Attachment, HumanAnswer, HumanRequestKind};
use honeypot_core::projection::{ProposalResolution, ThreadItem};
use honeypot_core::{
    Actor, AgentRef, Delivery, ExecutionId, ExecutionStatus, RequestId, TaskId, TaskUpdateKind,
    WorkDelivered,
};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::{agent_title, one_line, stamp};
use crate::points::human_words;
use crate::viewmodel;

/// One block of the thread, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Something that happened: a run started, the task was closed.
    Event {
        id: String,
        text: String,
        alert: bool,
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
        /// Its id in the conversation of `to`; `None`: it was written to the task.
        message: Option<String>,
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
    /// What an agent wants known. It waits for nothing.
    Update {
        id: String,
        from: AgentRef,
        kind: TaskUpdateKind,
        /// "Milestone", "Warning"…
        label: String,
        text: String,
        /// "2 earlier updates", when it stands for several.
        earlier: Option<String>,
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
        /// `None`: a permission.
        ask: Option<HumanRequestKind>,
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

impl Block {
    /// Of its entry in the thread.
    pub fn id(&self) -> &str {
        match self {
            Self::Event { id, .. }
            | Self::Human { id, .. }
            | Self::Concierge { id, .. }
            | Self::Agent { id, .. }
            | Self::Update { id, .. }
            | Self::Document { id, .. }
            | Self::Ask { id, .. }
            | Self::Answered { id, .. }
            | Self::Proposal { id, .. } => id,
        }
    }
}

/// The interruptions that another one of the same run follows, with nothing said in between: a
/// service that restarts while a request waits. And the one the run is still in.
fn cuts<'a>(thread: &'a TaskThread, runs: &[RunAgents]) -> (HashSet<&'a str>, Option<&'a str>) {
    let mut old = HashSet::new();
    let mut last: Option<(&ExecutionId, &str)> = None;
    for entry in &thread.entries {
        match &entry.item {
            ThreadItem::RunEnded {
                execution,
                status: ExecutionStatus::Interrupted,
                ..
            } => {
                if let Some((_, id)) = last.filter(|(run, _)| *run == execution) {
                    old.insert(id);
                }
                last = Some((execution, &entry.id));
            }
            // What waited is asked again after each one.
            ThreadItem::Question { answer: None, .. } | ThreadItem::Permission { .. } => {}
            _ => last = None,
        }
    }
    let live = |run: &ExecutionId| runs.iter().any(|r| r.execution == *run && r.live);
    let still = last.filter(|(run, _)| !live(run)).map(|(_, id)| id);
    (old, still)
}

/// The thread as the human reads it.
pub fn blocks(thread: &TaskThread, runs: &[RunAgents], now: Timestamp) -> Vec<Block> {
    let (old, still) = cuts(thread, runs);
    thread
        .entries
        .iter()
        .filter(|entry| !old.contains(entry.id.as_str()))
        .filter_map(|entry| {
            let id = entry.id.clone();
            let stamp = || stamp(entry.ts, now);
            let event = |text: String, alert: bool| Block::Event {
                id: id.clone(),
                text,
                alert,
            };
            Some(match &entry.item {
                ThreadItem::TaskCreated => {
                    event(trf("ui.thread.event.created", &[("time", stamp())]), false)
                }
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
                                (
                                    "name",
                                    crate::board::launcher_name(orchestration).to_owned(),
                                ),
                                ("time", stamp()),
                            ],
                        ),
                    },
                    false,
                ),
                ThreadItem::RunEnded { status, reason, .. } => {
                    let (key, alert) = match status {
                        ExecutionStatus::Succeeded => ("ui.thread.event.succeeded", false),
                        ExecutionStatus::Cancelled => ("ui.thread.event.cancelled", false),
                        ExecutionStatus::Failed => ("ui.thread.event.failed", true),
                        // Red while nobody took the work up again.
                        _ => ("ui.thread.event.interrupted", still == Some(id.as_str())),
                    };
                    let mut text = trf(key, &[("time", stamp())]).to_string();
                    // The one of an interruption is for developers, in English.
                    let failed = *status == ExecutionStatus::Failed;
                    if let Some(reason) = reason.as_ref().filter(|r| failed && !r.trim().is_empty())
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
                    message,
                } => Block::Human {
                    id,
                    text: human_words(text),
                    stamp: stamp(),
                    files: attachments.clone(),
                    execution: to.as_ref().map(|to| to.execution.clone()),
                    to: to.clone(),
                    waiting: !delivered,
                    message: message.clone(),
                },
                ThreadItem::Update {
                    from,
                    update,
                    text,
                    earlier,
                } => Block::Update {
                    id,
                    from: from.clone(),
                    kind: *update,
                    label: tr(match update {
                        TaskUpdateKind::Milestone => "ui.thread.update.milestone",
                        TaskUpdateKind::Warning => "ui.thread.update.warning",
                        TaskUpdateKind::Finding => "ui.thread.update.finding",
                    }),
                    text: text.trim().to_owned(),
                    earlier: (*earlier > 0).then(|| trn("ui.thread.update.earlier", earlier)),
                    stamp: stamp(),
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
                    missing,
                    answer: Some(answer),
                    ..
                } => Block::Answered {
                    id,
                    prompt: with_missing(request_text(*ask, prompt), missing),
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
                    missing,
                    ..
                } => Block::Ask {
                    id,
                    request: request.clone(),
                    ask: Some(*ask),
                    prompt: with_missing(request_text(*ask, prompt), missing),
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
                    ask: None,
                    prompt: trf(
                        "ui.chats.permission",
                        &[(
                            "tool",
                            viewmodel::tool_use_text(&viewmodel::tool_use(tool, input)),
                        )],
                    ),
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
                ThreadItem::TaskClosed => {
                    event(trf("ui.thread.event.closed", &[("time", stamp())]), false)
                }
                ThreadItem::Delivered { work } => event(delivered(work, stamp()), false),
                ThreadItem::TaskReopened => {
                    event(trf("ui.thread.event.reopened", &[("time", stamp())]), false)
                }
            })
        })
        .collect()
}

/// "Merged into main, 14:05": said by HoneyPot, whoever did it.
fn delivered(work: &WorkDelivered, time: String) -> String {
    match &work.how {
        Delivery::Merged { into, .. } => trf(
            "ui.thread.event.merged",
            &[("main", into.clone()), ("time", time)],
        ),
        Delivery::PullRequest { url } => trf(
            "ui.thread.event.proposed",
            &[("url", url.clone()), ("time", time)],
        ),
    }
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
    let prompt = match ask {
        HumanRequestKind::Review => review_words(prompt),
        _ => prompt.trim(),
    };
    match ask {
        HumanRequestKind::StepFailure => {
            trf("ui.board.ask.failure", &[("error", one_line(prompt))])
        }
        HumanRequestKind::Review if prompt.is_empty() => tr("ui.board.say.review"),
        _ => prompt.to_owned(),
    }
}

pub(super) fn answer_text(answer: &HumanAnswer) -> String {
    let with = |key: &str, more: &str| {
        let head = tr(key);
        match human_words(more) {
            more if more.is_empty() => head,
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
        HumanAnswer::Retry => tr("ui.thread.answer.retry"),
        HumanAnswer::Skip => tr("ui.thread.answer.skip"),
        HumanAnswer::Abort => tr("ui.thread.answer.abort"),
    }
}
