//! What the human had before them when they answered a review, and what they decided for the
//! points that were still open.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What becomes of the points still to do when a work is approved. One choice for all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenChoice {
    /// The task goes on, with these points only.
    SendBack,
    /// The task is approved, another one takes the points.
    NewTask,
    /// The task is approved and the points are dropped.
    Accept,
    /// The task is approved and the points are judged good. Journaled as point judgements.
    MarkDone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPoints {
    pub choice: OpenChoice,
    pub points: Vec<u64>,
}

/// See the module.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewSeen {
    /// The revision of the code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Name of a document of the task -> its version.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub documents: BTreeMap<String, u32>,
    /// The points they judged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenPoints>,
}

impl ReviewSeen {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
