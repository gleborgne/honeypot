//! The answers and the reactions of the human to a document.

use honeypot_core::{AgentRef, RemarkPlace};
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

/// A remark on a passage, kept until the human sends them all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRemark {
    pub version: u32,
    pub quote: String,
    pub text: String,
    #[serde(default)]
    pub places: Vec<RemarkPlace>,
}

/// The remarks to send, in the order they are read, and a word for all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendRemarks {
    pub ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// An answer to a question of a document: one of `option` and `text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub document: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Of the question the human saw: see `question_changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

/// All the answers the human gives at once. They leave in one message, with those no agent could
/// take before, and wake up the agent that asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendAnswers {
    pub answers: Vec<QuestionAnswer>,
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
