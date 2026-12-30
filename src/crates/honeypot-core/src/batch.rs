//! A batch of work: one request of the human, then the work that follows, until no agent of
//! that request works any more. HoneyPot cuts it from the journals ([`cut`]), never an AI.

use serde::{Deserialize, Serialize};

use crate::projection::{FileCount, Said, TestResult};
use crate::{DocumentKind, ExecutionId};

mod clock;
mod cut;
mod facts;
mod marks;
mod words;

pub use cut::{Family, at_rest, cut};
pub use marks::{FolderMark, Move, around, moves};
pub use words::{Word, words};

/// Longest request kept in a batch, in characters.
pub const ASKED_CHARS: usize = 500;
/// Most requests kept in a batch: the first one and the latest ones.
pub const MAX_ASKED: usize = 10;
/// Longest last message kept in a batch, in characters.
pub const LAST_WORDS_CHARS: usize = 500;
/// Most documents, agents… listed in the facts of a batch.
pub const MAX_LISTED: usize = 30;

/// The run and the sequence number of the event that opened the batch: the same journals always
/// give the same id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BatchId(String);

impl BatchId {
    pub fn new(execution: &ExecutionId, seq: u64) -> Self {
        Self(format!("{execution}-{seq}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The run whose event opened it.
    pub fn execution(&self) -> ExecutionId {
        let run = self.0.rsplit_once('-').map_or("", |(run, _)| run);
        run.into()
    }
}

impl From<String> for BatchId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl From<&str> for BatchId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl std::fmt::Display for BatchId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// How a batch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchOutcome {
    /// The agents went to the end of their turn.
    Ended,
    /// Stopped by the human, by a quota, by an error or by the end of the service.
    Interrupted,
}

/// The words of an agent, with who said them.
pub type Quote = Said;

/// What HoneyPot observed during a batch, frozen at its end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatchFacts {
    pub files: Option<FileCount>,
    /// The files written for sure, as their agents named them, in the order of the last change.
    pub paths: Vec<String>,
    pub tests: Option<TestResult>,
    /// The documents the agents published, at their last version.
    pub documents: Vec<BatchDocument>,
    /// The numbers of the points of the human an agent treated.
    pub points: Vec<u32>,
    /// The items an agent closed, by document.
    pub items: Vec<BatchItems>,
    /// The agents that worked, as the screens call them.
    pub agents: Vec<String>,
    /// Files made during the batch that nothing uses.
    pub orphans: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchDocument {
    pub name: String,
    pub version: u32,
    pub kind: DocumentKind,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItems {
    pub document: String,
    pub count: u32,
}

impl BatchFacts {
    /// Nothing changed: such a batch makes no entry. Tests and agents alone are no change.
    pub fn is_empty(&self) -> bool {
        self.files.is_none_or(|f| f.count == 0)
            && self.documents.is_empty()
            && self.points.is_empty()
            && self.items.is_empty()
    }
}

/// The text of a batch: an opinion, never a fact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatchNote {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<Focus>,
    pub done: Vec<String>,
    /// What the agents said is not done.
    pub left: Vec<String>,
    /// What the human has to decide.
    pub decide: Vec<String>,
    /// Where the task stands, in one sentence.
    pub now: Option<String>,
}

/// Presentation metadata only. The first two checked lines carry the actual claims.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    pub kind: FocusKind,
    pub source: Option<String>,
    pub comparison: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusKind {
    Audit,
    Fix,
    Feature,
    Measurement,
    Options,
    Design,
}

/// `text` without the spaces around it, cut to `max` characters.
pub fn cut_text(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(max.saturating_sub(1)).collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

#[cfg(test)]
mod tests;
