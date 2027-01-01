//! What only the human can try, over all the tasks. Every word comes written.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TriesView {
    /// "To try".
    pub title: String,
    /// What the list is for; that there is nothing to try, when it is empty.
    pub about: String,
    /// By where the human has to be, those of the phone first.
    pub groups: Vec<TryGroupView>,
    /// "It is not right": the button of a row, and the title of what it opens.
    pub not_right: String,
    pub note: String,
    pub send: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TryGroupView {
    /// "On your phone".
    pub title: String,
    pub rows: Vec<TryRowView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TryRowView {
    pub task: String,
    pub task_title: String,
    pub document: String,
    /// Unique in the document.
    pub id: String,
    pub text: String,
    /// What its box says to a screen reader.
    pub tick: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TryVerdictBody {
    Ok,
    Ko,
}

/// `POST /api/tasks/{id}/documents/{name}/tries/{try}/answer`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TryAnswerBody {
    /// `null` undoes the last answer.
    pub verdict: Option<TryVerdictBody>,
    /// What is not right.
    #[serde(default)]
    #[ts(optional)]
    pub note: Option<String>,
    /// `TryRowView::text`: the words the human read.
    pub text: String,
}

/// What the answer did, in a sentence.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TryToldView {
    pub text: String,
}
