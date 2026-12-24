//! What an agent reads when its conversation could not follow it to another account.

use honeypot_core::{EventEnvelope, ExecutionEvent};

use crate::turns::Outgoing;
use crate::unread::Sent;

/// How many of the last messages it reads again.
const MESSAGES: usize = 20;
/// The longest part of one message, in characters.
const MESSAGE_LEN: usize = 1_500;
/// The longest part of them all.
const TOTAL_LEN: usize = 12_000;

/// Told when a turn was cut and the conversation follows.
pub(crate) const CUT: &str = "Nothing was left of the account you were working under, and your \
     turn was cut. You go on now. Your conversation is the same and the files are as they were. \
     What you were doing may be half done: check before you do it again, then go on where you \
     stopped.";

/// The note a new session starts with. `skip`: the messages it is given besides.
pub(crate) fn note(
    events: &[EventEnvelope<ExecutionEvent>],
    agent: &str,
    skip: &[String],
) -> String {
    let mut out = String::from(
        "## You work under another account\n\nYou had started this work under another account of \
         your harness, and your conversation could not follow you here. Look first at what is \
         already done: files, documents, artifacts. What you were doing may be half done: check \
         before you do it again.\n",
    );
    let talk = last_messages(events, agent, skip);
    if !talk.is_empty() {
        out.push_str("\n### The end of your conversation\n");
        for (who, text) in talk {
            out.push_str(&format!("\n**{who}:**\n\n{text}\n"));
        }
    }
    out
}

/// The note in front of what the agent goes on with, with its instructions when `next` does not
/// have them.
pub(crate) fn hand_over(note: String, prompt: Option<&str>, next: Outgoing) -> Outgoing {
    let next = match prompt.map(str::trim_end) {
        Some(prompt) if !next.message().text.contains(prompt) => next.after(Some(Outgoing::text(
            format!("### What you were asked\n\n{prompt}\n\n### Now"),
        ))),
        _ => next,
    };
    next.after(Some(Outgoing::text(note)))
}

/// Who said what, in order.
fn last_messages(
    events: &[EventEnvelope<ExecutionEvent>],
    agent: &str,
    skip: &[String],
) -> Vec<(&'static str, String)> {
    let sent = Sent::of(events, agent);
    // With the id of a message of the human, which may change or go.
    let mut talk: Vec<(Option<&String>, &str)> = Vec::new();
    for env in events {
        match &env.event {
            ExecutionEvent::HumanMessage {
                agent: a, id, text, ..
            } if a == agent && !sent.waits(id) && !skip.contains(id) => {
                talk.push((Some(id), text));
            }
            ExecutionEvent::HumanMessageEdited {
                agent: a,
                message,
                text,
                ..
            } if a == agent => {
                for said in talk.iter_mut().filter(|(id, _)| *id == Some(message)) {
                    said.1 = text;
                }
            }
            ExecutionEvent::HumanMessageRemoved {
                agent: a, message, ..
            } if a == agent => talk.retain(|(id, _)| *id != Some(message)),
            ExecutionEvent::AgentMessage { agent: a, text, .. } if a == agent => {
                talk.push((None, text));
            }
            _ => {}
        }
    }
    let mut left = TOTAL_LEN;
    let mut out = Vec::new();
    for (id, text) in talk.into_iter().rev().take(MESSAGES) {
        let short = shorten(text.trim());
        let len = short.chars().count();
        if len > left {
            break;
        }
        left -= len;
        out.push((if id.is_some() { "The human" } else { "You" }, short));
    }
    out.reverse();
    out
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(MESSAGE_LEN) {
        Some((end, _)) => format!("{} […]", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use honeypot_core::{Actor, EventPayload, MessageDelivery, StepId};
    use jiff::Timestamp;

    use super::*;

    fn human(id: &str, text: &str) -> ExecutionEvent {
        ExecutionEvent::HumanMessage {
            step: StepId::from("s"),
            agent: "dev-1".into(),
            id: id.into(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: MessageDelivery::Immediate,
            by: Actor::Human,
        }
    }

    fn said(agent: &str, text: &str) -> ExecutionEvent {
        ExecutionEvent::AgentMessage {
            step: StepId::from("s"),
            agent: agent.into(),
            text: text.into(),
        }
    }

    fn journal(events: Vec<ExecutionEvent>) -> Vec<EventEnvelope<ExecutionEvent>> {
        (1..)
            .zip(events)
            .map(|(seq, event)| EventEnvelope {
                v: ExecutionEvent::SCHEMA_VERSION,
                seq,
                ts: Timestamp::UNIX_EPOCH,
                event,
            })
            .collect()
    }

    #[test]
    fn it_reads_the_end_of_its_own_conversation() {
        let events = journal(vec![
            human("m1", "Add a greeting."),
            said("dev-1", "On it."),
            said("dev-2", "Not mine."),
            human("m2", "In French."),
        ]);
        let note = note(&events, "dev-1", &["m2".to_owned()]);
        assert!(note.contains("**The human:**\n\nAdd a greeting.\n\n**You:**\n\nOn it."));
        assert!(!note.contains("Not mine."));
        assert!(!note.contains("In French."), "told besides");
    }

    #[test]
    fn a_long_conversation_loses_its_start() {
        let long = "é".repeat(MESSAGE_LEN + 10);
        let events = journal((0..40).map(|_| said("dev-1", &long)).collect());
        let note = note(&events, "dev-1", &[]);
        assert!(note.chars().count() < TOTAL_LEN + 1_000);
        assert!(note.contains("[…]"));
    }

    #[test]
    fn the_work_is_told_once() {
        let told = |next: &str| {
            hand_over("NOTE".into(), Some("PROMPT\n"), Outgoing::text(next))
                .message()
                .text
        };
        assert_eq!(told("PROMPT and more").matches("PROMPT").count(), 1);
        let text = told("go on");
        assert!(text.starts_with("NOTE") && text.contains("PROMPT") && text.ends_with("go on"));
    }
}
