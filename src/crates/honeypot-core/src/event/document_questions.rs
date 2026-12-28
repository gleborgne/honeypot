//! The questions a document asks the human, and what became of their answers.
//!
//! A question of a document and its answer are one object: the box of the document and the
//! decisions of the task show the same one. The answer goes to the author like a message of the
//! human, and it can change until that message is read.

use serde::{Deserialize, Serialize};

use crate::{Actor, AgentRef};

/// Most questions one version asks.
pub const MAX_QUESTIONS: usize = 5;
/// Most answers one question proposes.
pub const MAX_OPTIONS: usize = 6;

/// A decision the document leaves to the human.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentQuestion {
    /// Unique in the document (`q1`).
    pub id: String,
    pub text: String,
    /// What the answer changes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// None: only a free answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<QuestionOption>,
    /// The option the author would take. Absent when it has no opinion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
}

impl DocumentQuestion {
    pub fn option(&self, id: &str) -> Option<&QuestionOption> {
        self.options.iter().find(|o| o.id == id)
    }
}

/// An answer, or another one in its place while nobody read the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentQuestionAnswered {
    pub document: String,
    pub question: String,
    /// The option chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    /// The answer in the words of the human.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub by: Actor,
}

/// Where the message that carries the last answer to a question is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentAnswerDelivery {
    pub document: String,
    pub question: String,
    pub to: AgentRef,
    /// The message, in the run of `to`.
    pub message: String,
    pub status: AnswerDelivery,
    /// The answer is about to leave `to`, which did not read it, for another agent. Written
    /// before its message is taken back: that removal is then not the human's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moving: bool,
}

/// The human wrote to the agent that asks, or to one that takes its answers, instead of using the
/// card: what the document asks is no longer put to them, until its author asks it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentDiscussed {
    pub document: String,
    pub with: AgentRef,
    /// The message, in the run of `with`.
    pub message: String,
    /// The human took that message back before it was read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taken_back: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerDelivery {
    /// It waits for the end of the turn of the agent.
    Waiting,
    /// The agent has it: the answer does not change any more.
    Delivered,
    /// The human took the message back from the conversation. It is not sent again by itself.
    Removed,
}
