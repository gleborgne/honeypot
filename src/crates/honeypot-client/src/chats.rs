//! Chats and agent sessions: conversations, live state and messages with images.

use super::*;
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};

#[derive(Debug, Clone, PartialEq)]
pub struct ChatSummary {
    pub id: ChatId,
    pub title: String,
    /// `claude · sonnet`.
    pub agent: String,
    /// Name of the agent definition the chat runs (`chat` by default).
    pub agent_def: String,
    pub minutes_ago: u32,
}

/// What the human chose when opening a chat (§9). Empty fields take the `chat` agent's values.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewChat {
    /// Agent definition; `None` = the project's `chat` agent.
    pub agent: Option<String>,
    pub harness: Option<String>,
    pub model: Option<String>,
}

/// Where the images of a conversation are served from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AttachmentSource {
    Execution(ExecutionId),
    Chat(ChatId),
    /// The images of a task's description (`attachments/` next to the task).
    Task(ProjectId, TaskId),
    /// The pictures the documents of a task show.
    Documents(TaskId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChange {
    Created,
    Modified,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatDetail {
    pub summary: ChatSummary,
    /// The conversation, as the service folds it from the chat journal.
    pub entries: Vec<TranscriptEntry>,
    /// The running session; `None` when it is stopped (the next message starts it again).
    pub live: Option<LiveSession>,
    /// The permissions its agent waits for now. A request without a decision that is not here was
    /// taken back: its turn was stopped, or its session is gone.
    pub waiting: Vec<RequestId>,
    pub conversation: ConversationState,
    /// File the agent is writing right now.
    pub writing: Option<String>,
    pub home: String,
    pub changed: Vec<(String, FileChange)>,
}

/// A running agent session (`live` in the API).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveSession {
    /// A turn is running.
    pub busy: bool,
    pub accepts_images: bool,
    /// A message written during a turn waits for the turn end.
    pub queues_mid_turn: bool,
    /// Waits for the human to sign in to its harness; it goes on by itself then.
    pub signed_out: bool,
    /// Its account has nothing left: it waits for the reset, or for another account.
    pub out_of_credit: bool,
}

/// An agent of an execution that had a session (§6 "Mode chat").
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSession {
    /// Agent id (`dev-1`): the address of its messages and transcript.
    pub agent: String,
    /// Agent definition name (`dev`).
    pub name: String,
    pub step: String,
    pub harness: String,
    pub model: Option<String>,
    pub messages: usize,
    /// `None` when the agent is not running now.
    pub live: Option<LiveSession>,
    pub conversation: ConversationState,
}

/// One agent session read as a chat.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentTranscript {
    /// Earlier entries can be requested with a larger window.
    pub has_older: bool,
    pub agent: String,
    pub live: Option<LiveSession>,
    pub conversation: ConversationState,
    pub entries: Vec<TranscriptEntry>,
}

/// An image the human pasted or picked, sent with a message.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageAttachment {
    /// File name, or `image-1.png` for a pasted image (display only).
    pub name: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// A message from the human to an agent or a chat: text and images.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutgoingMessage {
    pub text: String,
    pub images: Vec<ImageAttachment>,
    /// Wait for the end of the running turn, even when the harness could read it at once. A
    /// message that waits can be edited, taken back or sent now ([`ConversationClient`]).
    pub hold: bool,
    /// The same message sent again with the same id is done once ([`honeypot_core::sent`]).
    pub id: Option<String>,
}
