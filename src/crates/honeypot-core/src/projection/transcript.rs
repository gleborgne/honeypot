//! Agent transcripts: an agent session read as a chat (§6 "Mode chat", §9).
//!
//! A transcript is folded from the execution journal (or a chat journal, which uses the same
//! events), so the journal stays the only store. It keeps the events of one agent id
//! (`dev-1`), in journal order: agent messages, tool calls with their results, permission
//! requests with their answers, human messages, turn ends and errors.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::accounts::AccountRef;
use crate::event::{
    AgentOutOfCredit, Attachment, BackgroundCommand, BackgroundCommandChanged, BackgroundStatus,
    EventEnvelope, ExecutionEvent, MessageDelivery, PermissionDecision,
};
use crate::session::SessionSettings;
use crate::{Actor, HarnessKind, RequestId, StepId};

/// One entry of a transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptEntry {
    /// Sequence number of the event that created the entry.
    pub seq: u64,
    pub ts: Timestamp,
    #[serde(flatten)]
    pub item: TranscriptItem,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TranscriptItem {
    /// A harness session started (first one, or a retry / resume).
    SessionStarted {
        step: StepId,
        name: String,
        harness: HarnessKind,
        #[serde(default)]
        model: Option<String>,
        /// `None`: the sign-in of the machine.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountRef>,
        /// The conversation could not follow to this account.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        handover: bool,
    },
    AgentMessage {
        text: String,
    },
    /// Pictures the agent put in its answer.
    AgentImages {
        attachments: Vec<Attachment>,
    },
    ToolCall {
        #[serde(default)]
        call_id: Option<String>,
        tool: String,
        input: serde_json::Value,
        /// Filled by the matching tool result.
        #[serde(default)]
        output: Option<serde_json::Value>,
        #[serde(default)]
        is_error: bool,
        /// When the result came.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended_at: Option<Timestamp>,
        /// The pictures it gave back.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    Permission {
        request: RequestId,
        tool: String,
        input: serde_json::Value,
        /// `None` while pending.
        #[serde(default)]
        decision: Option<PermissionDecision>,
        /// When the answer was given (time of the `PermissionAnswered` event).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered_at: Option<Timestamp>,
    },
    HumanMessage {
        id: String,
        text: String,
        #[serde(default)]
        attachments: Vec<Attachment>,
        delivery: MessageDelivery,
        /// False while a [`MessageDelivery::NextTurn`] message waits for the turn end.
        delivered: bool,
        #[serde(default, skip_serializing_if = "Actor::is_human")]
        from: Actor,
    },
    TurnCompleted,
    Error {
        message: String,
    },
    /// The human stopped the turn.
    TurnStopped,
    /// The harness summed up the conversation to make room.
    Compacted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens_before: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens_after: Option<u64>,
    },
    /// A command the agent left running while it did something else.
    BackgroundCommand {
        command: BackgroundCommand,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended_at: Option<Timestamp>,
    },
    /// The harness is signed out: the agent goes on after the sign-in.
    SignedOut,
    /// Nothing is left of the account: the agent goes on under another one, or when the credit
    /// is back.
    OutOfCredit {
        harness: HarnessKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountRef>,
    },
    /// The human changed the settings of the session.
    SettingsChanged {
        settings: SessionSettings,
    },
}

/// One agent of a journal that has a transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    /// Agent id (`dev-1`): the transcript key.
    pub agent: String,
    /// Agent definition name (`dev`).
    pub name: String,
    pub step: StepId,
    pub harness: HarnessKind,
    #[serde(default)]
    pub model: Option<String>,
    /// The account of its last session. `None`: the sign-in of the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountRef>,
    pub started_at: Timestamp,
    pub last_activity: Timestamp,
    /// Agent and human messages.
    pub messages: usize,
}

/// The transcript of `agent`, in the order the agent read it: a message that waited is where the
/// agent got it, not where it was written.
pub fn transcript(events: &[EventEnvelope<ExecutionEvent>], agent: &str) -> Vec<TranscriptEntry> {
    let mut out: Vec<TranscriptEntry> = Vec::new();
    // Index in `out` of tool calls by call id, and of permission requests by request id.
    let mut calls: BTreeMap<String, usize> = BTreeMap::new();
    let mut permissions: BTreeMap<RequestId, usize> = BTreeMap::new();
    // Index in `out` of the background commands which run.
    let mut background: BTreeMap<String, usize> = BTreeMap::new();
    let mut held: BTreeMap<String, usize> = BTreeMap::new();
    let mut removed: Vec<u64> = Vec::new();
    // Index in `out` of the messages that waited, with the index of what the agent did next.
    let mut read_late: BTreeMap<usize, usize> = BTreeMap::new();
    for env in events {
        let push = |out: &mut Vec<TranscriptEntry>, item| {
            out.push(TranscriptEntry {
                seq: env.seq,
                ts: env.ts,
                item,
            });
            out.len() - 1
        };
        match &env.event {
            ExecutionEvent::PermissionAnswered {
                request, decision, ..
            } => {
                if let Some(&i) = permissions.get(request)
                    && let TranscriptItem::Permission {
                        decision: d,
                        answered_at,
                        ..
                    } = &mut out[i].item
                {
                    *d = Some(*decision);
                    *answered_at = Some(env.ts);
                }
                continue;
            }
            event if event_agent(event) != Some(agent) => continue,
            _ => {}
        }
        match &env.event {
            ExecutionEvent::AgentSessionStarted {
                step,
                name,
                harness,
                model,
                account,
                handover,
                ..
            } => {
                // A command does not outlive the process it was started by.
                for (_, i) in std::mem::take(&mut background) {
                    end_background(&mut out[i].item, BackgroundStatus::Stopped, env.ts);
                }
                push(
                    &mut out,
                    TranscriptItem::SessionStarted {
                        step: step.clone(),
                        name: name.clone(),
                        harness: *harness,
                        model: model.clone(),
                        account: account.clone(),
                        handover: *handover,
                    },
                );
            }
            ExecutionEvent::AgentMessage { text, .. } => {
                push(
                    &mut out,
                    TranscriptItem::AgentMessage { text: text.clone() },
                );
            }
            ExecutionEvent::AgentImages { attachments, .. } => {
                push(
                    &mut out,
                    TranscriptItem::AgentImages {
                        attachments: attachments.clone(),
                    },
                );
            }
            ExecutionEvent::ToolCall {
                tool,
                input,
                call_id,
                ..
            } => {
                let i = push(
                    &mut out,
                    TranscriptItem::ToolCall {
                        call_id: call_id.clone(),
                        tool: tool.clone(),
                        input: input.clone(),
                        output: None,
                        is_error: false,
                        ended_at: None,
                        attachments: Vec::new(),
                    },
                );
                if let Some(id) = call_id {
                    calls.insert(id.clone(), i);
                }
            }
            ExecutionEvent::ToolResult {
                call_id,
                output,
                is_error,
                attachments,
                ..
            } => {
                if let Some(&i) = calls.get(call_id)
                    && let TranscriptItem::ToolCall {
                        output: o,
                        is_error: e,
                        ended_at,
                        attachments: a,
                        ..
                    } = &mut out[i].item
                {
                    a.clone_from(attachments);
                    *o = Some(output.clone());
                    *e = *is_error;
                    *ended_at = Some(env.ts);
                }
            }
            ExecutionEvent::PermissionRequested {
                request,
                tool,
                input,
                ..
            } => {
                let i = push(
                    &mut out,
                    TranscriptItem::Permission {
                        request: request.clone(),
                        tool: tool.clone(),
                        input: input.clone(),
                        decision: None,
                        answered_at: None,
                    },
                );
                permissions.insert(request.clone(), i);
            }
            ExecutionEvent::HumanMessage {
                id,
                text,
                attachments,
                delivery,
                by,
                ..
            } => {
                let i = push(
                    &mut out,
                    TranscriptItem::HumanMessage {
                        id: id.clone(),
                        text: text.clone(),
                        attachments: attachments.clone(),
                        delivery: *delivery,
                        delivered: *delivery == MessageDelivery::Immediate,
                        from: by.clone(),
                    },
                );
                held.insert(id.clone(), i);
            }
            ExecutionEvent::HumanMessageDelivered { message, .. } => {
                let next = out.len();
                if let Some(&i) = held.get(message)
                    && let TranscriptItem::HumanMessage { delivered, .. } = &mut out[i].item
                    && !std::mem::replace(delivered, true)
                {
                    read_late.insert(i, next);
                }
            }
            ExecutionEvent::HumanMessageEdited { message, text, .. } => {
                if let Some(&i) = held.get(message)
                    && let TranscriptItem::HumanMessage { text: t, .. } = &mut out[i].item
                {
                    t.clone_from(text);
                }
            }
            ExecutionEvent::HumanMessageRemoved { message, .. } => {
                removed.extend(held.remove(message).map(|i| out[i].seq));
            }
            ExecutionEvent::AgentTurnStopped { waiting, .. } => {
                for message in waiting {
                    if let Some(&i) = held.get(message)
                        && let TranscriptItem::HumanMessage {
                            delivered,
                            delivery,
                            ..
                        } = &mut out[i].item
                    {
                        *delivered = false;
                        *delivery = MessageDelivery::NextTurn;
                    }
                }
                push(&mut out, TranscriptItem::TurnStopped);
            }
            ExecutionEvent::ConversationCompacted {
                tokens_before,
                tokens_after,
                ..
            } => {
                push(
                    &mut out,
                    TranscriptItem::Compacted {
                        tokens_before: *tokens_before,
                        tokens_after: *tokens_after,
                    },
                );
            }
            ExecutionEvent::BackgroundCommandChanged(changed) => {
                let command = &changed.command;
                let running = command.status == BackgroundStatus::Running;
                match background.get(&command.id) {
                    Some(&i) if !running => {
                        background.remove(&command.id);
                        end_background(&mut out[i].item, command.status, env.ts);
                    }
                    None if running => {
                        let i = push(
                            &mut out,
                            TranscriptItem::BackgroundCommand {
                                command: command.clone(),
                                ended_at: None,
                            },
                        );
                        background.insert(command.id.clone(), i);
                    }
                    _ => {}
                }
            }
            ExecutionEvent::AgentSignedOut { .. } => {
                push(&mut out, TranscriptItem::SignedOut);
            }
            ExecutionEvent::AgentOutOfCredit(out_of) => {
                push(
                    &mut out,
                    TranscriptItem::OutOfCredit {
                        harness: out_of.harness,
                        account: out_of.account.clone(),
                    },
                );
            }
            ExecutionEvent::AgentSettingsChanged { settings, .. } => {
                push(
                    &mut out,
                    TranscriptItem::SettingsChanged {
                        settings: settings.clone(),
                    },
                );
            }
            ExecutionEvent::AgentTurnCompleted { .. } => {
                push(&mut out, TranscriptItem::TurnCompleted);
            }
            ExecutionEvent::AgentError { message, .. } => {
                push(
                    &mut out,
                    TranscriptItem::Error {
                        message: message.clone(),
                    },
                );
            }
            _ => {}
        }
    }
    let mut placed: Vec<((usize, bool), TranscriptEntry)> = out
        .into_iter()
        .enumerate()
        .map(|(i, entry)| match read_late.get(&i) {
            Some(&next) => ((next, false), entry),
            None => ((i, true), entry),
        })
        .filter(|(_, entry)| !removed.contains(&entry.seq))
        .collect();
    placed.sort_by_key(|(place, _)| *place);
    placed.into_iter().map(|(_, entry)| entry).collect()
}

fn end_background(item: &mut TranscriptItem, status: BackgroundStatus, at: Timestamp) {
    if let TranscriptItem::BackgroundCommand { command, ended_at } = item {
        command.status = status;
        *ended_at = Some(at);
    }
}

/// The agents of a journal that have a session, in start order.
pub fn sessions(events: &[EventEnvelope<ExecutionEvent>]) -> Vec<SessionSummary> {
    let mut out: Vec<SessionSummary> = Vec::new();
    for env in events {
        let Some(agent) = event_agent(&env.event) else {
            continue;
        };
        if let ExecutionEvent::AgentSessionStarted {
            step,
            name,
            harness,
            model,
            ..
        } = &env.event
            && !out.iter().any(|s| s.agent == agent)
        {
            out.push(SessionSummary {
                agent: agent.to_owned(),
                name: name.clone(),
                step: step.clone(),
                harness: *harness,
                model: model.clone(),
                account: None,
                started_at: env.ts,
                last_activity: env.ts,
                messages: 0,
            });
        }
        let Some(summary) = out.iter_mut().find(|s| s.agent == agent) else {
            continue;
        };
        summary.last_activity = env.ts;
        if let ExecutionEvent::AgentSessionStarted { account, .. } = &env.event {
            summary.account.clone_from(account);
        }
        if matches!(
            env.event,
            ExecutionEvent::AgentMessage { .. } | ExecutionEvent::HumanMessage { .. }
        ) {
            summary.messages += 1;
        }
        if matches!(env.event, ExecutionEvent::HumanMessageRemoved { .. }) {
            summary.messages = summary.messages.saturating_sub(1);
        }
    }
    out
}

/// The agent id an event belongs to, for the transcript events.
fn event_agent(event: &ExecutionEvent) -> Option<&str> {
    match event {
        ExecutionEvent::AgentSessionStarted { agent, .. }
        | ExecutionEvent::AgentMessage { agent, .. }
        | ExecutionEvent::AgentImages { agent, .. }
        | ExecutionEvent::ToolCall { agent, .. }
        | ExecutionEvent::ToolResult { agent, .. }
        | ExecutionEvent::PermissionRequested { agent, .. }
        | ExecutionEvent::HumanMessage { agent, .. }
        | ExecutionEvent::HumanMessageDelivered { agent, .. }
        | ExecutionEvent::HumanMessageEdited { agent, .. }
        | ExecutionEvent::HumanMessageRemoved { agent, .. }
        | ExecutionEvent::AgentTurnStopped { agent, .. }
        | ExecutionEvent::AgentSettingsChanged { agent, .. }
        | ExecutionEvent::ConversationCompacted { agent, .. }
        | ExecutionEvent::BackgroundCommandChanged(BackgroundCommandChanged { agent, .. })
        | ExecutionEvent::AgentSignedOut { agent, .. }
        | ExecutionEvent::AgentOutOfCredit(AgentOutOfCredit { agent, .. })
        | ExecutionEvent::AgentTurnCompleted { agent, .. }
        | ExecutionEvent::AgentError { agent, .. } => Some(agent),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;

    fn step() -> StepId {
        StepId::from("implement")
    }

    #[test]
    fn a_background_command_is_one_entry_until_its_end() {
        let changed = |id: &str, status| {
            ExecutionEvent::BackgroundCommandChanged(BackgroundCommandChanged {
                step: step(),
                agent: "dev-1".into(),
                command: BackgroundCommand {
                    id: id.into(),
                    kind: Default::default(),
                    description: "Runs the tests".into(),
                    status,
                },
            })
        };
        let started = ExecutionEvent::AgentSessionStarted {
            step: step(),
            agent: "dev-1".into(),
            name: "dev".into(),
            harness: HarnessKind::Claude,
            model: None,
            account: None,
            handover: false,
        };
        let events = envelopes(vec![
            changed("old", BackgroundStatus::Running),
            started,
            changed("a", BackgroundStatus::Running),
            changed("a", BackgroundStatus::Done),
            // Told again by a harness that resumes, and the end of one nobody saw start.
            changed("a", BackgroundStatus::Stopped),
            changed("unknown", BackgroundStatus::Stopped),
            changed("b", BackgroundStatus::Running),
        ]);
        let shown: Vec<_> = transcript(&events, "dev-1")
            .into_iter()
            .filter_map(|e| match e.item {
                TranscriptItem::BackgroundCommand { command, ended_at } => {
                    Some((command.id, command.status, ended_at))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("old".into(), BackgroundStatus::Stopped, Some(events[1].ts)),
                ("a".into(), BackgroundStatus::Done, Some(events[3].ts)),
                ("b".into(), BackgroundStatus::Running, None),
            ]
        );
    }

    #[test]
    fn waiting_messages_change_until_they_are_delivered() {
        let sent = |id: &str, delivery| ExecutionEvent::HumanMessage {
            step: step(),
            agent: "dev-1".into(),
            id: id.into(),
            text: id.into(),
            attachments: Vec::new(),
            delivery,
            by: Actor::Human,
        };
        let events = envelopes(vec![
            sent("m1", MessageDelivery::NextTurn),
            sent("m2", MessageDelivery::NextTurn),
            sent("m3", MessageDelivery::Immediate),
            ExecutionEvent::HumanMessageRemoved {
                step: step(),
                agent: "dev-1".into(),
                message: "m1".into(),
            },
            ExecutionEvent::HumanMessageEdited {
                step: step(),
                agent: "dev-1".into(),
                message: "m2".into(),
                text: "better".into(),
            },
            ExecutionEvent::AgentTurnStopped {
                step: step(),
                agent: "dev-1".into(),
                waiting: vec!["m3".into()],
            },
        ]);
        let out = transcript(&events, "dev-1");
        assert_eq!(out.len(), 3);
        assert!(matches!(&out[0].item,
            TranscriptItem::HumanMessage { text, delivered: false, .. } if text == "better"));
        assert!(matches!(&out[1].item,
            TranscriptItem::HumanMessage { id, delivered: false, delivery: MessageDelivery::NextTurn, .. }
                if id == "m3"));
        assert_eq!(out[2].item, TranscriptItem::TurnStopped);
    }

    #[test]
    fn a_message_sent_now_passes_before_the_ones_that_still_wait() {
        let sent = |id: &str| ExecutionEvent::HumanMessage {
            step: step(),
            agent: "dev-1".into(),
            id: id.into(),
            text: id.into(),
            attachments: Vec::new(),
            delivery: MessageDelivery::NextTurn,
            by: Actor::Human,
        };
        let read = |id: &str| ExecutionEvent::HumanMessageDelivered {
            step: step(),
            agent: "dev-1".into(),
            message: id.into(),
        };
        let says = |text: &str| ExecutionEvent::AgentMessage {
            step: step(),
            agent: "dev-1".into(),
            text: text.into(),
        };
        let over = || ExecutionEvent::AgentTurnCompleted {
            step: step(),
            agent: "dev-1".into(),
            usage: None,
        };
        let events = envelopes(vec![
            sent("m1"),
            sent("m2"),
            ExecutionEvent::AgentTurnStopped {
                step: step(),
                agent: "dev-1".into(),
                waiting: Vec::new(),
            },
            read("m2"),
            says("answer to m2"),
            over(),
            read("m1"),
            says("answer to m1"),
            over(),
        ]);
        let order: Vec<String> = transcript(&events, "dev-1")
            .into_iter()
            .filter_map(|e| match e.item {
                TranscriptItem::HumanMessage { text, .. }
                | TranscriptItem::AgentMessage { text } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["m2", "answer to m2", "m1", "answer to m1"]);
    }

    #[test]
    fn folds_one_agent_into_a_chat() {
        let events = envelopes(vec![
            ExecutionEvent::AgentSessionStarted {
                step: step(),
                agent: "dev-1".into(),
                name: "dev".into(),
                harness: HarnessKind::Fake,
                model: None,
                account: None,
                handover: false,
            },
            ExecutionEvent::AgentMessage {
                step: step(),
                agent: "other-1".into(),
                text: "not mine".into(),
            },
            ExecutionEvent::ToolCall {
                step: step(),
                agent: "dev-1".into(),
                tool: "Read".into(),
                input: serde_json::json!({"path": "a"}),
                call_id: Some("t1".into()),
            },
            ExecutionEvent::PermissionRequested {
                request: RequestId::from("p1"),
                step: step(),
                agent: "dev-1".into(),
                tool: "Bash".into(),
                input: serde_json::Value::Null,
            },
            ExecutionEvent::ToolResult {
                step: step(),
                agent: "dev-1".into(),
                call_id: "t1".into(),
                output: serde_json::json!("content"),
                is_error: false,
                attachments: vec![Attachment {
                    id: "r1-0".into(),
                    media_type: "image/png".into(),
                    size: 3,
                    file: "r1-0.png".into(),
                }],
            },
            ExecutionEvent::PermissionAnswered {
                request: RequestId::from("p1"),
                decision: PermissionDecision::AllowOnce,
                device: None,
            },
            ExecutionEvent::HumanMessage {
                step: step(),
                agent: "dev-1".into(),
                id: "m1".into(),
                text: "also add tests".into(),
                attachments: Vec::new(),
                delivery: MessageDelivery::NextTurn,
                by: Actor::Human,
            },
            ExecutionEvent::AgentTurnCompleted {
                step: step(),
                agent: "dev-1".into(),
                usage: None,
            },
            ExecutionEvent::HumanMessageDelivered {
                step: step(),
                agent: "dev-1".into(),
                message: "m1".into(),
            },
            ExecutionEvent::AgentMessage {
                step: step(),
                agent: "dev-1".into(),
                text: "Tests added.".into(),
            },
        ]);
        let items: Vec<TranscriptItem> = transcript(&events, "dev-1")
            .into_iter()
            .map(|e| e.item)
            .collect();
        assert_eq!(items.len(), 6);
        assert!(
            matches!(&items[1], TranscriptItem::ToolCall { output: Some(o), ended_at: Some(at), attachments, .. }
                if o == "content" && *at == events[4].ts && attachments[0].file == "r1-0.png")
        );
        assert!(matches!(
            &items[2],
            TranscriptItem::Permission {
                decision: Some(PermissionDecision::AllowOnce),
                answered_at: Some(at),
                ..
            } if *at == events[5].ts
        ));
        assert_eq!(items[3], TranscriptItem::TurnCompleted);
        assert!(matches!(
            &items[4],
            TranscriptItem::HumanMessage {
                delivered: true,
                delivery: MessageDelivery::NextTurn,
                ..
            }
        ));

        let sessions = sessions(&events);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].agent, "dev-1");
        assert_eq!(sessions[0].messages, 2);
    }
}
