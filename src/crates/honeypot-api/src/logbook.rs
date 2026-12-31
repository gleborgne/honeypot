//! The logbook of a task, and what the concierge writes from it.

use honeypot_core::batch::BatchId;
use honeypot_core::projection::{BatchEntry, Standing};
use serde::{Deserialize, Serialize};

/// The latest batches of a task.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Logbook {
    /// Latest last.
    pub entries: Vec<BatchEntry>,
    /// Older ones, not given.
    #[serde(default)]
    pub more: u32,
    /// Where the task stands, in the words of the last note.
    #[serde(default)]
    pub standing: Option<Standing>,
    /// The batches whose note is being written.
    #[serde(default)]
    pub writing: Vec<BatchId>,
    /// Why the concierge writes no note now: the code of a reason.
    #[serde(default)]
    pub note_unavailable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestText {
    pub title: String,
    pub body: String,
}
