//! A remark the human writes on a passage of a document, until they send them all.
//!
//! It only steers the work in progress: no number, no status, no line in the journal. Remarks live
//! in a file of the task, and leave together in one message to the author of the document.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most remarks waiting in one task.
pub const MAX_REMARKS: usize = 200;
/// Longest text of a remark, and of the words that go with all of them, in characters.
pub const MAX_REMARK_CHARS: usize = 4_000;
/// Longest passage, in characters.
pub const MAX_REMARK_QUOTE_CHARS: usize = 20_000;

/// One part of the passage, as it reads on screen: a passage may cross several blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemarkPlace {
    /// The block of the text, from 0.
    pub block: usize,
    /// Where it starts in what this block shows, in bytes.
    pub start: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remark {
    pub id: String,
    pub at: Timestamp,
    pub text: String,
    pub document: String,
    /// The version it was written on.
    pub version: u32,
    pub quote: String,
    /// Without any, only the quote says what it is about.
    #[serde(default)]
    pub places: Vec<RemarkPlace>,
}
