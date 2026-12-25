//! What the human prepares alone: their points "for me" and the review they are writing.
//!
//! Like [`crate::PrivateNote`], these drafts live in files of the task, outside its journal: no
//! agent, no concierge and no prompt ever gets them, and no projection knows them.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{PointPlace, RequestId, ReviewNote};

/// Most private points kept for one task.
pub const MAX_PRIVATE_POINTS: usize = 500;

/// Most comments in one draft of a review.
pub const MAX_DRAFT_COMMENTS: usize = 500;

/// Longest text of a private point, of a comment, of the code under it or of the message.
pub const MAX_DRAFT_CHARS: usize = 20_000;

/// A point the human keeps for themselves. It has no number: it gets one the day it is shared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivatePoint {
    pub id: String,
    pub at: Timestamp,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Box<PointPlace>>,
}

/// The review the human is writing, the same on each of their devices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDraft {
    /// Goes up at each write, also when the draft is emptied: a device that read an older one
    /// cannot write over what another one wrote. `0`: nothing was ever written.
    #[serde(default)]
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
    /// The review it is written for, when an agent asked for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<RequestId>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub comments: Vec<ReviewNote>,
}

impl ReviewDraft {
    pub fn is_empty(&self) -> bool {
        self.message.trim().is_empty() && self.comments.is_empty()
    }

    /// Whether it is short enough to be kept.
    pub fn fits(&self) -> bool {
        let short = |text: &str| text.chars().count() <= MAX_DRAFT_CHARS;
        self.comments.len() <= MAX_DRAFT_COMMENTS
            && short(&self.message)
            && self
                .comments
                .iter()
                .all(|c| short(&c.text) && short(&c.code) && short(&c.path))
    }
}
