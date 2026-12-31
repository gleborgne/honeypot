//! The answers and the reactions of the human to a document.

use honeypot_core::AgentRef;
use serde::{Deserialize, Serialize};

/// Where the answer to a question of a document stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerState {
    /// Nobody could take it yet: it goes to the next agent that works on it.
    Kept,
    Waiting,
    Delivered,
    /// The human took its message back.
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReactionKind {
    /// For the human only: no agent ever gets it.
    Note,
    /// A question to the author.
    Ask,
    /// A point that leaves with the next review.
    Review,
    Point,
}

/// What a reaction made. Sent back as it is to take it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Made {
    Note {
        id: String,
    },
    Message {
        #[serde(flatten)]
        to: AgentRef,
        id: String,
    },
    Point {
        id: u64,
    },
}
