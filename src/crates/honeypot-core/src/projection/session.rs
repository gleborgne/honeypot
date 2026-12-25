//! What a journal says of the session of one agent: its settings, its context, and the
//! message a harness signed out, or without credit, left without an answer.

use crate::event::{AgentOutOfCredit, Attachment, EventEnvelope, ExecutionEvent};
use crate::session::{ContextUse, SessionSettings};

/// The settings the human chose for `agent`.
pub fn agent_settings(events: &[EventEnvelope<ExecutionEvent>], agent: &str) -> SessionSettings {
    events
        .iter()
        .rev()
        .find_map(|env| match &env.event {
            ExecutionEvent::AgentSettingsChanged {
                agent: a, settings, ..
            } if a == agent => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// What the context of `agent` holds now. A session on another model forgets the numbers of
/// the previous one, and a compaction those of the longer conversation.
pub fn agent_context(events: &[EventEnvelope<ExecutionEvent>], agent: &str) -> ContextUse {
    let mut context = ContextUse::default();
    let mut session = None;
    for env in events {
        match &env.event {
            ExecutionEvent::AgentSessionStarted {
                agent: a,
                harness,
                model,
                handover,
                ..
            } if a == agent => {
                let now = (*harness, model.clone());
                if *handover || session.as_ref().is_some_and(|before| *before != now) {
                    context = ContextUse::default();
                }
                session = Some(now);
            }
            ExecutionEvent::AgentContext {
                agent: a,
                context: c,
                ..
            } if a == agent => context = *c,
            ExecutionEvent::ConversationCompacted {
                agent: a,
                tokens_after,
                ..
            } if a == agent => context.tokens = *tokens_after,
            _ => {}
        }
    }
    context
}

/// The message a harness signed out, or without credit, left without an answer, while nobody
/// played it again.
pub fn unanswered(
    events: &[EventEnvelope<ExecutionEvent>],
    agent: &str,
) -> Option<(String, Vec<Attachment>)> {
    let mut left = None;
    for env in events {
        match &env.event {
            ExecutionEvent::AgentSignedOut {
                agent: a,
                text,
                attachments,
                ..
            }
            | ExecutionEvent::AgentOutOfCredit(AgentOutOfCredit {
                agent: a,
                text,
                attachments,
                ..
            }) if a == agent => left = Some((text.clone(), attachments.clone())),
            // It works again: whatever happens next, it has the message.
            ExecutionEvent::AgentMessage { agent: a, .. }
            | ExecutionEvent::AgentImages { agent: a, .. }
            | ExecutionEvent::ToolCall { agent: a, .. }
            | ExecutionEvent::AgentTurnCompleted { agent: a, .. }
            | ExecutionEvent::AgentTurnStopped { agent: a, .. }
                if a == agent =>
            {
                left = None;
            }
            _ => {}
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;
    use crate::session::{AccessMode, SettingsChange};
    use crate::{HarnessKind, StepId};

    fn started(model: &str) -> ExecutionEvent {
        ExecutionEvent::AgentSessionStarted {
            step: StepId::from("s"),
            agent: "dev-1".into(),
            name: "dev".into(),
            harness: HarnessKind::Fake,
            model: Some(model.into()),
            account: None,
            handover: false,
        }
    }

    fn context(agent: &str, tokens: u64) -> ExecutionEvent {
        ExecutionEvent::AgentContext {
            step: StepId::from("s"),
            agent: agent.into(),
            context: ContextUse {
                tokens: Some(tokens),
                window: Some(200_000),
            },
        }
    }

    #[test]
    fn context_is_the_last_report_of_the_agent() {
        let mut events = vec![started("a"), context("dev-1", 10), context("other-1", 99)];
        let read = |events: &[ExecutionEvent]| agent_context(&envelopes(events.to_vec()), "dev-1");
        assert_eq!(read(&events).tokens, Some(10));
        events.push(ExecutionEvent::ConversationCompacted {
            step: StepId::from("s"),
            agent: "dev-1".into(),
            tokens_before: Some(10),
            tokens_after: None,
        });
        assert_eq!(
            read(&events),
            ContextUse {
                tokens: None,
                window: Some(200_000)
            },
            "the size after a compaction is unknown until the harness says it"
        );
        events.extend([context("dev-1", 4), started("a")]);
        assert_eq!(read(&events).tokens, Some(4));
        events.push(started("b"));
        assert_eq!(read(&events), ContextUse::default());
    }

    #[test]
    fn a_change_keeps_what_it_does_not_name() {
        let settings = SessionSettings {
            mode: AccessMode::Full,
            model: Some("opus".into()),
            effort: None,
        };
        let changed = settings.with(&SettingsChange {
            effort: Some("high".into()),
            ..SettingsChange::default()
        });
        assert_eq!(changed.mode, AccessMode::Full);
        assert_eq!(changed.model.as_deref(), Some("opus"));
        assert_eq!(changed.effort.as_deref(), Some("high"));
    }

    #[test]
    fn a_message_is_unanswered_until_a_turn_ends() {
        let mut events = vec![ExecutionEvent::AgentSignedOut {
            step: StepId::from("s"),
            agent: "dev-1".into(),
            text: "do it".into(),
            attachments: Vec::new(),
        }];
        let left = unanswered(&envelopes(events.clone()), "dev-1");
        assert_eq!(left.unwrap().0, "do it");
        events.push(ExecutionEvent::AgentTurnCompleted {
            step: StepId::from("s"),
            agent: "dev-1".into(),
            usage: None,
        });
        assert!(unanswered(&envelopes(events), "dev-1").is_none());
    }
}
