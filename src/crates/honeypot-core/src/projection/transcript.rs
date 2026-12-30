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
    let mut out = Vec::new();
    TranscriptIndex::default().extend(&mut out, events, agent);
    out
}

/// Matching state for one agent. Keep it together with its entries and feed
/// only the appended suffix. Entries stay in display order between updates.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TranscriptIndex {
    calls: BTreeMap<String, usize>,
    permissions: BTreeMap<RequestId, usize>,
    background: BTreeMap<String, usize>,
    held: BTreeMap<String, usize>,
    // Display position, then original position to break ties on late delivery.
    order: Vec<((usize, bool), usize)>,
    discarded: usize,
}

impl TranscriptIndex {
    /// Returns true if the suffix could have changed the entries.
    pub fn extend(
        &mut self,
        out: &mut Vec<TranscriptEntry>,
        events: &[EventEnvelope<ExecutionEvent>],
        agent: &str,
    ) -> bool {
        let mut affected = false;
        let Self {
            calls,
            permissions,
            background,
            held,
            order,
            discarded,
        } = self;
        let mut removed = std::collections::BTreeSet::new();
        let mut changed = false;
        for env in events {
            let mut push = |out: &mut Vec<TranscriptEntry>, item| {
                let position = order.len() + *discarded;
                order.push(((position, true), position));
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
                        affected = true;
                        *d = Some(*decision);
                        *answered_at = Some(env.ts);
                    }
                    continue;
                }
                event if event_agent(event) != Some(agent) => continue,
                _ => {}
            }
            affected = true;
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
                    for (_, i) in std::mem::take(background) {
                        end_background(&mut out[i].item, BackgroundStatus::Stopped, env.ts);
                    }
                    push(
                        out,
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
                    push(out, TranscriptItem::AgentMessage { text: text.clone() });
                }
                ExecutionEvent::AgentImages { attachments, .. } => {
                    push(
                        out,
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
                        out,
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
                        out,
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
                        out,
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
                    let next = order.len() + *discarded;
                    if let Some(&i) = held.get(message)
                        && let TranscriptItem::HumanMessage { delivered, .. } = &mut out[i].item
                        && !std::mem::replace(delivered, true)
                    {
                        order[i].0 = (next, false);
                        changed = true;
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
                    if let Some(i) = held.remove(message) {
                        removed.insert(i);
                        changed = true;
                    }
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
                    push(out, TranscriptItem::TurnStopped);
                }
                ExecutionEvent::ConversationCompacted {
                    tokens_before,
                    tokens_after,
                    ..
                } => {
                    push(
                        out,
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
                                out,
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
                    push(out, TranscriptItem::SignedOut);
                }
                ExecutionEvent::AgentOutOfCredit(out_of) => {
                    push(
                        out,
                        TranscriptItem::OutOfCredit {
                            harness: out_of.harness,
                            account: out_of.account.clone(),
                        },
                    );
                }
                ExecutionEvent::AgentSettingsChanged { settings, .. } => {
                    push(
                        out,
                        TranscriptItem::SettingsChanged {
                            settings: settings.clone(),
                        },
                    );
                }
                ExecutionEvent::AgentTurnCompleted { .. } => {
                    push(out, TranscriptItem::TurnCompleted);
                }
                ExecutionEvent::AgentError { message, .. } => {
                    push(
                        out,
                        TranscriptItem::Error {
                            message: message.clone(),
                        },
                    );
                }
                _ => {}
            }
        }
        if !changed {
            return affected;
        }
        // A move or deletion changes every subsequent index. Remap even
        // pending matches, including tools and permissions spanning the move.
        let mut permutation: Vec<_> = (0..out.len()).filter(|i| !removed.contains(i)).collect();
        permutation.sort_unstable_by_key(|&i| order[i]);
        let mut new_index = vec![0; out.len()];
        for (new, &old) in permutation.iter().enumerate() {
            new_index[old] = new;
        }
        for i in calls
            .values_mut()
            .chain(permissions.values_mut())
            .chain(background.values_mut())
            .chain(held.values_mut())
        {
            *i = new_index[*i];
        }
        *discarded += removed.len();
        *order = permutation.iter().map(|&i| order[i]).collect();
        let mut previous: Vec<_> = std::mem::take(out).into_iter().map(Some).collect();
        out.extend(permutation.into_iter().map(|i| {
            previous[i]
                .take()
                .expect("each position in the permutation occurs once")
        }));
        affected
    }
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
mod tests;
