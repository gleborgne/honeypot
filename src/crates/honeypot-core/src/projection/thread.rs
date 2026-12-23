//! The thread of a task: its conversation, without the noise of the agents at work.
//!
//! Folded from the task journal and from the journal of each run; the caller merges both by
//! time. It keeps what the human reads or writes: messages, the answers they got, the last
//! word of the agents in charge, questions, documents, proposals, and the start and end of
//! the runs. Everything else stays in the transcripts.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::{
    AnswerSource, Attachment, EventEnvelope, ExecutionEvent, HumanAnswer, HumanRequestKind,
    MessageDelivery, RunOrigin, TaskEvent,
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
        /// Its id in the conversation of its agent; absent when it was written to the task.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// What an agent answered to the human, or its last word if it leads its run.
    AgentMessage {
        from: AgentRef,
        text: String,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub answer: HumanAnswer,
    pub by: Actor,
    #[serde(default)]
    pub source: Option<AnswerSource>,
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
    for env in events {
        let item = match &env.event {
            TaskEvent::TaskCreated { .. } => ThreadItem::TaskCreated,
            TaskEvent::TaskClosed => ThreadItem::TaskClosed,
            TaskEvent::TaskReopened => ThreadItem::TaskReopened,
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
            TaskEvent::MessagePosted { by, text, .. } => ThreadItem::Message {
                from: by.clone(),
                to: None,
                text: text.clone(),
                attachments: Vec::new(),
                delivered: true,
                message: None,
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
            } => out.push(entry(ThreadItem::Question {
                execution: execution.clone(),
                request: request.clone(),
                step: step.clone(),
                agent: agent.clone(),
                ask: *kind,
                prompt: prompt.clone(),
                options: options.clone(),
                answer: None,
                withdrawn: false,
            })),
            ExecutionEvent::HumanAnswered {
                request: answered,
                answer: given,
                by,
                source,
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
mod tests {
    use super::*;
    use crate::AgentRole;
    use crate::projection::test_util::envelopes;

    fn registered(agent: &str, parent: Option<&str>) -> ExecutionEvent {
        ExecutionEvent::AgentRegistered {
            step: "build".into(),
            agent: agent.to_owned(),
            name: agent.to_owned(),
            role: AgentRole::Supervisor,
            repo: None,
            parent: parent.map(str::to_owned),
            label: None,
            worktree: None,
            key: None,
            prompt: None,
        }
    }

    fn says(agent: &str, text: &str) -> ExecutionEvent {
        ExecutionEvent::AgentMessage {
            step: "build".into(),
            agent: agent.to_owned(),
            text: text.to_owned(),
        }
    }

    fn turn_ends(agent: &str) -> ExecutionEvent {
        ExecutionEvent::AgentTurnCompleted {
            step: "build".into(),
            agent: agent.to_owned(),
        }
    }

    fn succeeds(agent: &str) -> ExecutionEvent {
        ExecutionEvent::AgentStatusChanged {
            step: "build".into(),
            agent: agent.to_owned(),
            status: AgentRunStatus::Succeeded,
        }
    }

    fn human(agent: &str, id: &str, delivery: MessageDelivery) -> ExecutionEvent {
        ExecutionEvent::HumanMessage {
            step: "build".into(),
            agent: agent.to_owned(),
            id: id.to_owned(),
            text: "How far are you?".to_owned(),
            attachments: Vec::new(),
            delivery,
            by: Actor::Human,
        }
    }

    fn asks(request: &str) -> ExecutionEvent {
        ExecutionEvent::HumanRequested {
            request: request.into(),
            step: "build".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: "Which one?".into(),
            agent: Some("dev-2".into()),
            options: vec!["A".into(), "B".into()],
        }
    }

    fn permission(request: &str) -> ExecutionEvent {
        ExecutionEvent::PermissionRequested {
            request: request.into(),
            step: "build".into(),
            agent: "dev-2".into(),
            tool: "Bash".into(),
            input: serde_json::Value::Null,
        }
    }

    fn run(events: Vec<ExecutionEvent>) -> Vec<ThreadItem> {
        run_thread(&"e1".into(), &envelopes(events))
            .into_iter()
            .map(|e| e.item)
            .collect()
    }

    fn texts(items: &[ThreadItem]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|i| match i {
                ThreadItem::AgentMessage { text, .. } | ThreadItem::Message { text, .. } => {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_the_last_word_of_the_agents_in_charge_is_kept() {
        let items = run(vec![
            registered("lead-1", None),
            says("lead-1", "I start."),
            registered("dev-2", Some("lead-1")),
            says("dev-2", "Done, child."),
            turn_ends("dev-2"),
            succeeds("dev-2"),
            says("lead-1", "All done."),
            turn_ends("lead-1"),
            succeeds("lead-1"),
        ]);
        assert_eq!(texts(&items), ["All done."]);
    }

    #[test]
    fn a_message_gets_the_answer_of_the_turn_that_read_it() {
        let items = run(vec![
            registered("lead-1", None),
            registered("dev-2", Some("lead-1")),
            human("dev-2", "m1", MessageDelivery::NextTurn),
            says("dev-2", "Still on the old work."),
            turn_ends("dev-2"),
            ExecutionEvent::HumanMessageDelivered {
                step: "build".into(),
                agent: "dev-2".into(),
                message: "m1".into(),
            },
            says("dev-2", "Half way."),
            turn_ends("dev-2"),
            says("dev-2", "Not for the human."),
            turn_ends("dev-2"),
        ]);
        assert_eq!(texts(&items), ["How far are you?", "Half way."]);
        assert!(matches!(
            items[0],
            ThreadItem::Message {
                delivered: true,
                ..
            }
        ));
    }

    #[test]
    fn a_message_that_waits_is_named_edited_and_taken_back() {
        let held = |id: &str| human("dev-1", id, MessageDelivery::NextTurn);
        let items = run(vec![
            held("m1"),
            held("m2"),
            ExecutionEvent::HumanMessageEdited {
                step: "s".into(),
                agent: "dev-1".into(),
                message: "m1".into(),
                text: "Better".into(),
            },
            ExecutionEvent::HumanMessageRemoved {
                step: "s".into(),
                agent: "dev-1".into(),
                message: "m2".into(),
            },
        ]);
        let [
            ThreadItem::Message {
                message,
                text,
                delivered,
                ..
            },
        ] = items.as_slice()
        else {
            panic!("{items:?}");
        };
        assert_eq!(
            (message.as_deref(), text.as_str(), *delivered),
            (Some("m1"), "Better", false)
        );
    }

    #[test]
    fn questions_stay_with_their_answer_and_permissions_leave() {
        let items = run(vec![
            asks("q1"),
            permission("p1"),
            asks("q2"),
            permission("p2"),
            ExecutionEvent::HumanAnswered {
                request: "q1".into(),
                answer: HumanAnswer::Reply { text: "B".into() },
                by: Actor::Human,
                source: None,
            },
            ExecutionEvent::PermissionAnswered {
                request: "p1".into(),
                decision: crate::PermissionDecision::AllowOnce,
            },
        ]);
        assert_eq!(items.len(), 3, "{items:?}");
        let ThreadItem::Question {
            agent,
            options,
            answer: Some(answer),
            ..
        } = &items[0]
        else {
            panic!("{items:?}");
        };
        assert_eq!(agent.as_deref(), Some("dev-2"));
        assert_eq!(options.len(), 2);
        assert_eq!(answer.by, Actor::Human);
        assert!(matches!(
            &items[1],
            ThreadItem::Question {
                answer: None,
                withdrawn: false,
                ..
            }
        ));
        assert!(
            matches!(&items[2], ThreadItem::Permission { request, .. } if *request == "p2".into())
        );
    }

    #[test]
    fn the_end_of_a_run_closes_its_requests() {
        let items = run(vec![
            asks("q1"),
            permission("p1"),
            ExecutionEvent::StatusChanged {
                status: ExecutionStatus::Cancelled,
                reason: None,
            },
        ]);
        assert_eq!(items.len(), 2, "{items:?}");
        assert!(matches!(
            items[0],
            ThreadItem::Question {
                withdrawn: true,
                ..
            }
        ));
        assert!(matches!(items[1], ThreadItem::RunEnded { .. }));
    }

    #[test]
    fn a_document_shows_once_and_a_proposal_with_its_outcome() {
        let published = |version| TaskEvent::DocumentPublished {
            document: "audit".into(),
            kind: DocumentKind::Audit,
            title: "Audit".into(),
            summary: "Slow queries".into(),
            version,
            by: Actor::Human,
            items: Vec::new(),
        };
        let thread = task_thread(&envelopes(vec![
            published(1),
            TaskEvent::TaskProposed {
                proposal: "p".into(),
                execution: "e1".into(),
                title: "Add an index".into(),
                description: String::new(),
                success_criteria: Vec::new(),
                proposed_by: "dev-2".into(),
                step: "build".into(),
            },
            published(2),
            TaskEvent::TaskProposalResolved {
                proposal: "p".into(),
                accepted_as: Some("t2".into()),
            },
        ]));
        assert_eq!(thread.len(), 2, "{thread:?}");
        assert!(matches!(
            &thread[0].item,
            ThreadItem::Proposal {
                resolution: ProposalResolution::Accepted,
                ..
            }
        ));
        assert!(matches!(
            &thread[1].item,
            ThreadItem::Document { version: 2, .. }
        ));
    }
}
