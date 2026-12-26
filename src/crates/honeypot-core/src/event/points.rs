//! The points of a task in its journal: what the human says about them, and what is about to
//! happen with them, written before it happens.
//!
//! The intention travels in optional fields of `PointsSubmitted`, not in an event of its own: a
//! journal that holds an unknown event does not open at all in an older version, while unknown
//! fields are skipped. An older version reads an intention as "no point was sent", which is what
//! is known at that moment.

use serde::{Deserialize, Serialize};

use super::{NoteSide, OpenChoice};
use crate::{ExecutionId, ProjectId, RequestId, TaskId};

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
    /// An agent that has a conversation: a message of the human.
    Agent {
        execution: ExecutionId,
        agent: String,
        /// The message that carries the points.
        message: String,
    },
    /// Nowhere: the human approves the work that a review shows, and the points follow. The ids
    /// are those still to do.
    Approval {
        execution: ExecutionId,
        request: RequestId,
        /// What becomes of the points still to do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<OpenChoice>,
        /// Answered points the human said nothing of: the approval finds them good.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        accepted: Vec<u64>,
    },
}

/// Something the human said about one point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointChanged {
    pub id: u64,
    pub change: PointChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PointChange {
    /// What they think of the answer: good, or to do again with a note.
    Judged {
        good: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// The version of the work they had before them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<String>,
    },
    /// Nothing received it: it is as if it was never asked.
    Withdrawn,
    /// Not to be done any more. What was said about it stays.
    Dropped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Undoes the last withdrawal, drop or judgement.
    Restored,
    /// Another task takes it.
    MovedTo { task: TaskId },
    /// Its sending was cancelled before anything read it: it is available again.
    TakenBack,
}

/// The order the human gave. The points left out keep theirs, after these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointsOrdered {
    pub ids: Vec<u64>,
}

/// The points leave by themselves at a later moment. `None` cancels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointsPromised {
    pub ids: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<PointPromise>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointPromise {
    /// The next launch, or the next message to the agent in charge.
    NextBatch,
    /// The next time the human asks for corrections.
    Review,
}

/// The points were in something this agent read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointsReceived {
    pub ids: Vec<u64>,
    pub execution: ExecutionId,
    pub agent: String,
}

/// This task was made of points of another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFollows {
    pub task: TaskId,
    pub points: Vec<u64>,
}

/// What the human was looking at when they wrote a point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PointPlace {
    Code {
        /// The repository, when the task has several.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<String>,
        side: NoteSide,
        lines: PlaceLines,
        excerpt: String,
    },
    Message {
        /// The entry of the thread.
        entry: String,
        excerpt: String,
    },
    Document {
        name: String,
        version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
        excerpt: String,
    },
    Terminal {
        excerpt: String,
    },
}

/// Lines of a file, from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceLines {
    pub start: u32,
    /// Included.
    pub end: u32,
}
