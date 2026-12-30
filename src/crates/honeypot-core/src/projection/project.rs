//! State of a project journal: its free chats.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{EventEnvelope, ProjectEvent};
use crate::{ChatId, HarnessKind};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectState {
    pub chats: BTreeMap<ChatId, ChatRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRecord {
    pub harness: HarnessKind,
    pub model: Option<String>,
    pub created_at: Timestamp,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

impl Projection for ProjectState {
    type Event = ProjectEvent;
    /// Version 5: the tasks left for their own journals.
    const STATE_VERSION: u32 = 5;

    fn apply(&mut self, envelope: &EventEnvelope<ProjectEvent>) {
        match &envelope.event {
            ProjectEvent::ChatCreated {
                chat,
                harness,
                model,
                agent,
                title,
            } => {
                self.chats.insert(
                    chat.clone(),
                    ChatRecord {
                        harness: *harness,
                        model: model.clone(),
                        created_at: envelope.ts,
                        agent: agent.clone(),
                        title: title.clone(),
                    },
                );
            }
            ProjectEvent::ChatDeleted { chat } => {
                self.chats.remove(chat);
            }
        }
    }
}
