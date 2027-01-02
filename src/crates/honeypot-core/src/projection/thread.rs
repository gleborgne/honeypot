//! The thread of a task: its conversation, without the noise of the agents at work.
//!
//! Folded from the task journal and from the journal of each run; the caller merges both by
//! time. It keeps what the human reads or writes: messages, the answers they got, the last
//! word of the agents in charge, questions, documents, proposals, and the start and end of
//! the runs. Everything else stays in the transcripts.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

mod updates;

use crate::event::{
    AnswerSource, Attachment, EventEnvelope, ExecutionEvent, HumanAnswer, HumanRequestKind,
    MessageDelivery, RunOrigin, TaskEvent, TaskUpdateKind, WorkDelivered,
};
use crate::{
    Actor, AgentRef, AgentRunStatus, DocumentKind, ExecutionId, ExecutionStatus, RequestId, StepId,
    TaskId,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadEntry {
    /// Stable: `<journal>:<seq>`, where the journal is `task` or the id of a run.
    pub id: String,
    pub ts: Timestamp,
    #[serde(flatten)]
    pub item: ThreadItem,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadItem {
    TaskCreated,
    RunStarted {
        execution: ExecutionId,
        orchestration: String,
        /// The agent that started it; absent for a run of the human.
        #[serde(default)]
        origin: Option<RunOrigin>,
    },
    /// The run is over, or was interrupted.
    RunEnded {
        execution: ExecutionId,
        status: ExecutionStatus,
        #[serde(default)]
        reason: Option<String>,
    },
    /// The human or the concierge wrote.
    Message {
        from: Actor,
        #[serde(default)]
        to: Option<AgentRef>,
        text: String,
        #[serde(default)]
        attachments: Vec<Attachment>,
        /// False while the message waits for the end of the running turn.
        delivered: bool,
        /// Its id: in the conversation of its agent, or in the journal of the task without `to`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// What an agent answered to the human, or its last word if it leads its run.
    AgentMessage {
        from: AgentRef,
        text: String,
    },
    /// What an agent wants the human to know. It asks for nothing.
    Update {
        from: AgentRef,
        update: TaskUpdateKind,
        text: String,
        /// How many updates of this agent it stands for besides itself.
        #[serde(default)]
        earlier: u32,
    },
    Question {
        execution: ExecutionId,
        request: RequestId,
        step: StepId,
        /// The agent that asks; absent when the run itself asks (gate, failure).
        #[serde(default)]
        agent: Option<String>,
        ask: HumanRequestKind,
        prompt: String,
        #[serde(default)]
        options: Vec<String>,
        /// The files a gate shows that nobody wrote.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<String>,
        /// Absent while nobody answered.
        #[serde(default)]
        answer: Option<QuestionAnswer>,
        /// Nobody will answer: its step was cancelled, or its run is over.
        withdrawn: bool,
    },
    /// A permission still waiting for the human. Answered ones leave the thread.
    Permission {
        execution: ExecutionId,
        request: RequestId,
        agent: String,
        tool: String,
        input: serde_json::Value,
    },
    /// The latest version of a document, at the time it was published.
    Document {
        name: String,
        document_kind: DocumentKind,
        title: String,
        summary: String,
        version: u32,
        by: Actor,
    },
    Proposal {
        proposal: String,
        from: AgentRef,
        title: String,
        description: String,
        resolution: ProposalResolution,
        #[serde(default)]
        accepted_as: Option<TaskId>,
    },
    TaskClosed,
    TaskReopened,
    /// The work was merged, or proposed as a pull request.
    Delivered {
        work: WorkDelivered,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub answer: HumanAnswer,
    pub by: Actor,
    #[serde(default)]
    pub source: Option<AnswerSource>,
    /// The id of the message that answered ([`crate::sent`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalResolution {
    Open,
    Accepted,
    Dismissed,
}

/// What the task journal brings to the thread.
pub fn task_thread(events: &[EventEnvelope<TaskEvent>]) -> Vec<ThreadEntry> {
    let mut out: Vec<ThreadEntry> = Vec::new();
    let settled: BTreeSet<&str> = events
        .iter()
        .filter_map(|env| match &env.event {
            TaskEvent::MessageSettled { id } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    for env in events {
        let item = match &env.event {
            TaskEvent::TaskCreated { .. } => ThreadItem::TaskCreated,
            TaskEvent::TaskClosed => ThreadItem::TaskClosed,
            TaskEvent::TaskReopened => ThreadItem::TaskReopened,
            TaskEvent::WorkDelivered(work) => ThreadItem::Delivered { work: work.clone() },
            TaskEvent::ExecutionCreated {
                execution,
                orchestration,
                origin,
                ..
            } => ThreadItem::RunStarted {
                execution: execution.clone(),
                orchestration: orchestration.clone(),
                origin: origin.clone(),
            },
            TaskEvent::MessagePosted {
                id,
                by,
                text,
                to_sort,
            } => ThreadItem::Message {
                from: by.clone(),
                to: None,
                text: text.clone(),
                attachments: Vec::new(),
                delivered: !to_sort || settled.contains(id.as_str()),
                message: Some(id.clone()),
            },
            TaskEvent::DocumentPublished {
                document,
                kind,
                title,
                summary,
                version,
                by,
                ..
            } => {
                out.retain(
                    |e| !matches!(&e.item, ThreadItem::Document { name, .. } if name == document),
                );
                ThreadItem::Document {
                    name: document.clone(),
                    document_kind: *kind,
                    title: title.clone(),
                    summary: summary.clone(),
                    version: *version,
                    by: by.clone(),
                }
            }
            TaskEvent::TaskProposed {
                proposal,
                execution,
                title,
                description,
                proposed_by,
                ..
            } => ThreadItem::Proposal {
                proposal: proposal.clone(),
                from: AgentRef {
                    execution: execution.clone(),
                    agent: proposed_by.clone(),
                },
                title: title.clone(),
                description: description.clone(),
                resolution: ProposalResolution::Open,
                accepted_as: None,
            },
            TaskEvent::TaskProposalResolved {
                proposal: resolved,
                accepted_as: task,
            } => {
                for entry in &mut out {
                    if let ThreadItem::Proposal {
                        proposal,
                        resolution,
                        accepted_as,
                        ..
                    } = &mut entry.item
                        && proposal == resolved
                    {
                        *resolution = match task {
                            Some(_) => ProposalResolution::Accepted,
                            None => ProposalResolution::Dismissed,
                        };
                        accepted_as.clone_from(task);
                    }
                }
                continue;
            }
            _ => continue,
        };
        out.push(ThreadEntry {
            id: format!("task:{}", env.seq),
            ts: env.ts,
            item,
        });
    }
    out
}

impl ThreadEntry {
    /// Whether the message this entry shows reached its agent.
    fn delivered_mut(&mut self) -> Option<&mut bool> {
        match &mut self.item {
            ThreadItem::Message { delivered, .. } => Some(delivered),
            _ => None,
        }
    }
}

/// The entry of the message `id`, from the entries by message.
fn message_entry<'a>(
    entries: &'a mut [ThreadEntry],
    by_message: &BTreeMap<&str, String>,
    id: &str,
) -> Option<&'a mut ThreadEntry> {
    let entry = by_message.get(id)?;
    entries.iter_mut().find(|e| e.id == *entry)
}

/// What the journal of run `execution` brings to the thread.
pub fn run_thread(
    execution: &ExecutionId,
    events: &[EventEnvelope<ExecutionEvent>],
) -> Vec<ThreadEntry> {
    let mut out: Vec<ThreadEntry> = Vec::new();
    // Agents nobody created: the ones in charge.
    let mut roots: BTreeSet<&str> = BTreeSet::new();
    let mut last_words: BTreeMap<&str, ThreadEntry> = BTreeMap::new();
    // Agents that read a message of the human in their running turn.
    let mut answering: BTreeSet<&str> = BTreeSet::new();
    // The entry of each message of the human.
    let mut messages: BTreeMap<&str, String> = BTreeMap::new();
    let at = |agent: &str| AgentRef {
        execution: execution.clone(),
        agent: agent.to_owned(),
    };
    for env in events {
        let entry = |item| ThreadEntry {
            id: format!("{execution}:{}", env.seq),
            ts: env.ts,
            item,
        };
        match &env.event {
            ExecutionEvent::AgentRegistered { agent, parent, .. } if parent.is_none() => {
                roots.insert(agent);
            }
            ExecutionEvent::AgentMessage { agent, text, .. } if !text.trim().is_empty() => {
                last_words.insert(
                    agent,
                    entry(ThreadItem::AgentMessage {
                        from: at(agent),
                        text: text.clone(),
                    }),
                );
            }
            ExecutionEvent::AgentTurnStopped { agent, waiting, .. } => {
                for message in waiting {
                    if let Some(delivered) =
                        message_entry(&mut out, &messages, message).and_then(|e| e.delivered_mut())
                    {
                        *delivered = false;
                    }
                }
                if answering.remove(agent.as_str()) {
                    out.extend(last_words.remove(agent.as_str()));
                }
            }
            ExecutionEvent::HumanMessageEdited { message, text, .. } => {
                if let Some(entry) = message_entry(&mut out, &messages, message)
                    && let ThreadItem::Message { text: t, .. } = &mut entry.item
                {
                    t.clone_from(text);
                }
            }
            ExecutionEvent::HumanMessageRemoved { message, .. } => {
                if let Some(id) = messages.remove(message.as_str()) {
                    out.retain(|e| e.id != id);
                }
            }
            ExecutionEvent::AgentTurnCompleted { agent, .. } => {
                if answering.remove(agent.as_str()) {
                    out.extend(last_words.remove(agent.as_str()));
                }
            }
            ExecutionEvent::AgentStatusChanged { agent, status, .. } => {
                let ended = matches!(status, AgentRunStatus::Succeeded | AgentRunStatus::Failed);
                if ended && roots.contains(agent.as_str()) {
                    out.extend(last_words.remove(agent.as_str()));
                }
            }
            ExecutionEvent::HumanMessage {
                agent,
                id,
                text,
                attachments,
                delivery,
                by,
                ..
            } => {
                let delivered = *delivery == MessageDelivery::Immediate;
                let entry = entry(ThreadItem::Message {
                    from: by.clone(),
                    to: Some(at(agent)),
                    text: text.clone(),
                    attachments: attachments.clone(),
                    delivered,
                    message: Some(id.clone()),
                });
                if delivered {
                    answering.insert(agent);
                }
                messages.insert(id, entry.id.clone());
                out.push(entry);
            }
            ExecutionEvent::HumanMessageDelivered { agent, message, .. } => {
                answering.insert(agent);
                if let Some(delivered) =
                    message_entry(&mut out, &messages, message).and_then(|e| e.delivered_mut())
                {
                    *delivered = true;
                }
            }
            ExecutionEvent::HumanRequested {
                request,
                step,
                kind,
                prompt,
                agent,
                options,
                missing,
            } => out.push(entry(ThreadItem::Question {
                execution: execution.clone(),
                request: request.clone(),
                step: step.clone(),
                agent: agent.clone(),
                ask: *kind,
                prompt: prompt.clone(),
                options: options.clone(),
                missing: missing.clone(),
                answer: None,
                withdrawn: false,
            })),
            ExecutionEvent::HumanAnswered {
                request: answered,
                answer: given,
                by,
                source,
                message,
                ..
            } => {
                for entry in &mut out {
                    if let ThreadItem::Question {
                        request, answer, ..
                    } = &mut entry.item
                        && request == answered
                    {
                        *answer = Some(QuestionAnswer {
                            answer: given.clone(),
                            by: by.clone(),
                            source: source.clone(),
                            message: message.clone(),
                            at: env.ts,
                        });
                    }
                }
            }
            ExecutionEvent::PermissionRequested {
                request,
                agent,
                tool,
                input,
                ..
            } => out.push(entry(ThreadItem::Permission {
                execution: execution.clone(),
                request: request.clone(),
                agent: agent.clone(),
                tool: tool.clone(),
                input: input.clone(),
            })),
            ExecutionEvent::PermissionAnswered { request, .. } => {
                withdraw(&mut out, |r| r == request);
            }
            ExecutionEvent::RequestsWithdrawn { requests, .. } => {
                withdraw(&mut out, |r| requests.contains(r));
            }
            ExecutionEvent::TaskUpdate(update) => {
                let entry = entry(ThreadItem::Update {
                    from: at(&update.agent),
                    update: update.kind,
                    text: update.text.trim().to_owned(),
                    earlier: 0,
                });
                updates::add(&mut out, entry);
            }
            ExecutionEvent::StatusChanged { status, reason } if is_stop(*status) => {
                withdraw(&mut out, |_| true);
                out.push(entry(ThreadItem::RunEnded {
                    execution: execution.clone(),
                    status: *status,
                    reason: reason.clone(),
                }));
            }
            _ => {}
        }
    }
    // An answer keeps the time it was written, not the time its turn ended.
    out.sort_by_key(|e| e.ts);
    out
}

/// Closes the open requests that `gone` accepts.
fn withdraw(thread: &mut Vec<ThreadEntry>, gone: impl Fn(&RequestId) -> bool) {
    thread.retain_mut(|entry| match &mut entry.item {
        ThreadItem::Permission { request, .. } => !gone(request),
        ThreadItem::Question {
            request,
            answer: None,
            withdrawn,
            ..
        } => {
            *withdrawn |= gone(request);
            true
        }
        _ => true,
    });
}

fn is_stop(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Succeeded
            | ExecutionStatus::Failed
            | ExecutionStatus::Cancelled
            | ExecutionStatus::Interrupted
    )
}

#[cfg(test)]
mod tests;
