//! Messages between agents: what is sent, and what becomes of it.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A message for an agent of the run, written by another agent of this run or of another run
/// of the task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMailSent {
    /// Unique in the journal.
    pub id: String,
    /// Running id of the reader (`dev-1`).
    pub to: String,
    /// Running id of the author. From another run: `dev-1 of <run>`.
    pub from: String,
    /// What the author is called.
    pub from_name: String,
    pub text: String,
    /// The author expects an answer or an action. The reader does not finish without having
    /// received it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_reply: bool,
    /// The message it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// When the author stops counting on an answer. The message stays valid after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Timestamp>,
}

impl AgentMailSent {
    /// It wakes its reader up, and keeps it from finishing: a request, or the answer to one.
    pub fn is_pressing(&self) -> bool {
        self.needs_reply || self.reply_to.is_some()
    }
}

/// What became of a message between agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailOutcome {
    /// Handed to the session of its reader. It does not say that it was understood.
    Submitted,
    /// The reader wrote back.
    Answered,
    /// The reader ended without having received it.
    Undelivered,
}
