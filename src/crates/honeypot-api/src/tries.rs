//! What only the human can try, over all the tasks.

use honeypot_core::{TaskId, TryPlace, TryVerdict};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A try nobody answered yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTry {
    pub task: TaskId,
    pub task_title: String,
    /// Name of the document that asks it.
    pub document: String,
    /// Unique in the document.
    pub id: String,
    pub place: TryPlace,
    pub text: String,
    pub asked_at: Timestamp,
}

/// What the human saw.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerTry {
    /// `None`: undoes the last answer.
    #[serde(default)]
    pub verdict: Option<TryVerdict>,
    /// What is wrong. Only with [`TryVerdict::Ko`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The text the human had before them: the answer never goes to other words. `None`: not
    /// compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// What an answer did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TryAnswered {
    /// The number of the point it made in the task.
    #[serde(default)]
    pub point: Option<u32>,
}
