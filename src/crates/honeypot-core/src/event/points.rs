//! What is about to happen with the points of a task, written before it happens.
//!
//! The intention travels in optional fields of `PointsSubmitted`, not in an event of its own: a
//! journal that holds an unknown event does not open at all in an older version, while unknown
//! fields are skipped. An older version reads an intention as "no point was sent", which is what
//! is known at that moment.

use serde::{Deserialize, Serialize};

use crate::{ExecutionId, ProjectId, RequestId};

/// The points are about to go out. A `PointsSubmitted` that `settles` the same key follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointsSending {
    /// Names this attempt: it goes out once, or not at all.
    pub key: String,
    pub ids: Vec<u64>,
    pub to: PointsTo,
}

/// Where the points go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PointsTo {
    /// A new run of the task.
    Launch {
        project: ProjectId,
        orchestration: String,
    },
    /// The answer to a review: corrections.
    Review {
        execution: ExecutionId,
        request: RequestId,
    },
}
