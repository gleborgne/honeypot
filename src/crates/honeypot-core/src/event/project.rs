//! The journal of a project.

use serde::{Deserialize, Serialize};

use super::EventPayload;
use crate::{ChatId, HarnessKind};

/// Project journal: its free chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProjectEvent {
    /// A free chat (§9) was opened: an agent session on the project outside any execution.
    ChatCreated {
        chat: ChatId,
        harness: HarnessKind,
        model: Option<String>,
        /// Agent definition the chat runs (`chat` by default).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        /// Title shown in the chat list (the first message, shortened).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// The human deleted a chat: its folder goes too.
    ChatDeleted { chat: ChatId },
}

impl EventPayload for ProjectEvent {
    /// Version 2: the tasks left for their own journals ([`TaskEvent`](super::TaskEvent)). Journals of
    /// version 1 are converted as a whole by the store, not event by event.
    const SCHEMA_VERSION: u32 = 2;
}
