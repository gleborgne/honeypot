//! What the human noted for themselves about a passage of a document.
//!
//! These notes live in a file of the task, outside its journal: no agent, no concierge and no
//! prompt ever gets them, and no projection knows them.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most notes kept for one task.
pub const MAX_PRIVATE_NOTES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateNote {
    pub id: String,
    pub at: Timestamp,
    /// The words of the human. Empty: they only kept the passage.
    #[serde(default)]
    pub text: String,
    pub document: String,
    pub version: u32,
    #[serde(default)]
    pub quote: String,
}
