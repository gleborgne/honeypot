//! The human messages a journal says an agent never read: they wait again when it comes back.

use std::path::Path;

use honeypot_core::{Actor, Attachment, EventEnvelope, ExecutionEvent, MessageDelivery};
use honeypot_harness::UserMessage;

use crate::mailbox::InboxMessage;
use crate::messages::load_images;

#[derive(Debug, Clone)]
struct Message {
    id: String,
    by: Actor,
    text: String,
    attachments: Vec<Attachment>,
    unread: bool,
}

/// What the human wrote to one agent, in order.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sent(Vec<Message>);

impl Sent {
    pub fn of(events: &[EventEnvelope<ExecutionEvent>], to: &str) -> Self {
        let mut sent = Self::default();
        for env in events {
            match &env.event {
                ExecutionEvent::HumanMessage {
                    agent,
                    id,
                    text,
                    attachments,
                    delivery,
                    by,
                    ..
                } if agent == to => sent.0.push(Message {
                    id: id.clone(),
                    by: by.clone(),
                    text: text.clone(),
                    attachments: attachments.clone(),
                    unread: *delivery == MessageDelivery::NextTurn,
                }),
                ExecutionEvent::HumanMessageDelivered { agent, message, .. } if agent == to => {
                    sent.find(message, |m| m.unread = false);
                }
                ExecutionEvent::HumanMessageEdited {
                    agent,
                    message,
                    text,
                    ..
                } if agent == to => sent.find(message, |m| m.text.clone_from(text)),
                ExecutionEvent::HumanMessageRemoved { agent, message, .. } if agent == to => {
                    sent.0.retain(|m| m.id != *message);
                }
                ExecutionEvent::AgentTurnStopped { agent, waiting, .. } if agent == to => {
                    for message in waiting {
                        sent.find(message, |m| m.unread = true);
                    }
                }
                _ => {}
            }
        }
        sent
    }

    fn find(&mut self, id: &str, f: impl FnOnce(&mut Message)) {
        if let Some(message) = self.0.iter_mut().find(|m| m.id == id) {
            f(message);
        }
    }

    /// Whether `id` still waits.
    pub fn waits(&self, id: &str) -> bool {
        self.0.iter().any(|m| m.unread && m.id == id)
    }

    /// The messages that wait, with their images from `dir`.
    pub fn unread(&self, dir: &Path) -> Vec<InboxMessage> {
        self.0
            .iter()
            .filter(|m| m.unread)
            .map(|m| InboxMessage {
                id: m.id.clone(),
                message: UserMessage {
                    text: m.text.clone(),
                    images: load_images(dir, &m.attachments),
                },
                attachments: m.attachments.clone(),
                by: m.by.clone(),
                delivery: MessageDelivery::NextTurn,
                hold: false,
                tracked: false,
            })
            .collect()
    }
}
