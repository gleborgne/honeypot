//! A document on the phone: one of its versions, what changed since the last reading, and what the
//! human does with a passage.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::QuestionView;

/// `GET /api/tasks/{id}/documents/{name}`, and `…/versions/{version}` for one of its versions.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DocumentView {
    pub title: String,
    /// Markdown. Its links open the web or a document of the same task, nothing else.
    pub text: String,
    /// The one shown.
    pub version: u32,
    /// "Version 3".
    pub version_label: String,
    /// "Dev, at 10:20".
    pub signed: String,
    /// "The code changed 3 times since".
    pub stale: Option<String>,
    pub old: Option<OldVersionView>,
    /// The newest first. Empty for an older service.
    pub versions: Vec<VersionLineView>,
    pub essential: Option<TitledText>,
    pub since: Option<SinceReadView>,
    pub decide: Option<ToDecideView>,
    /// What may be done with a passage; empty for an older version.
    pub gestures: Vec<GestureView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TitledText {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct OldVersionView {
    pub text: String,
    /// "Go to version 3".
    pub go: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct VersionLineView {
    pub version: u32,
    pub title: String,
    pub detail: String,
    pub shown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SinceReadView {
    /// "Since you last read it", then "version 2".
    pub title: String,
    pub from: String,
    pub text: String,
    /// "See the 3 changes".
    pub see: String,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ToDecideView {
    pub title: String,
    pub left: Option<String>,
    pub cards: Vec<QuestionView>,
}

/// `GET …/documents/{name}/compare/{version}`: what changed from that version to the newest.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CompareView {
    /// The newest version: the one compared here.
    pub version: u32,
    /// The title of the document.
    pub document: String,
    /// "Version 3, compared with version 2, your last reading".
    pub text: String,
    pub title: String,
    pub detail: String,
    /// "Leave the comparison".
    pub leave: String,
    pub parts: Vec<ComparedView>,
}

/// `POST …/documents/{name}/explain/{version}`: the same changes in the words of the concierge.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ExplainedView {
    /// The version it speaks of. Another one than [`CompareView::version`]: written meanwhile.
    pub version: u32,
    /// Takes the place of [`CompareView::detail`].
    pub detail: String,
    /// `None`: it is off, or has nothing to say.
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum ComparedView {
    /// Folded under "3 parts without a change".
    Same {
        label: String,
        text: String,
    },
    Heading {
        text: String,
    },
    Changed {
        words: Vec<WordView>,
    },
    Added {
        text: String,
    },
    Removed {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct WordView {
    pub change: WordChangeView,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum WordChangeView {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GestureKind {
    /// For the human only.
    Note,
    /// A question to the author, sent at once.
    Ask,
    /// Kept for the next review.
    Review,
    /// A point an agent will handle.
    Point,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GestureView {
    pub kind: GestureKind,
    pub label: String,
    /// Where it goes.
    pub detail: String,
    /// The sheet where it is written.
    pub title: String,
    pub placeholder: String,
    pub send: String,
}

/// `POST …/documents/{name}/react`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ReactBody {
    /// One for each gesture: sent twice, done once.
    pub key: String,
    pub kind: GestureKind,
    /// The version on the screen.
    pub version: u32,
    /// The passage.
    pub quote: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReactedView {
    /// "Note kept in the notes of the task".
    pub text: String,
    /// "Undo"; `None` once it left.
    pub undo: Option<String>,
    pub undone: String,
    /// Sent back as it is to take it back.
    pub made: MadeView,
}

/// `POST /api/tasks/{id}/reactions/undo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export)]
pub enum MadeView {
    Note {
        id: String,
    },
    Message {
        execution: String,
        agent: String,
        id: String,
    },
    Point {
        #[ts(type = "number")]
        id: u64,
    },
}
