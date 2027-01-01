//! Where the code of a task stands, and what sends it out of its branch.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/tasks/{id}/branches`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BranchesView {
    /// "3 branches, 5 files not committed"; empty when there is nothing.
    pub text: String,
    /// Where the code stands, branch by branch, and how it can leave.
    pub lines: Vec<WorkLineView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct WorkLineView {
    pub place: String,
    /// Only when there are several.
    pub name: Option<String>,
    pub facts: Vec<WorkFactView>,
    /// `None`: not now.
    pub merge: Option<LeaveView>,
    pub propose: Option<LeaveView>,
    /// The address of the pull request already open.
    pub pull_request: Option<String>,
    /// To send back: the code that is on the screen.
    pub seen: String,
}

/// "Not in main yet".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct WorkFactView {
    pub text: String,
    /// Nothing is left to do there.
    pub settled: bool,
}

/// A way out, and what its sheet asks.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LeaveView {
    pub button: String,
    pub title: String,
    pub why: String,
    /// Files are committed first: the message to start from.
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LeaveWay {
    Merge,
    PullRequest,
}

/// `POST /api/tasks/{id}/leave`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LeaveBody {
    /// Like [`super::MessageBody::key`].
    pub key: String,
    pub place: String,
    pub way: LeaveWay,
    /// [`LeaveView::message`], as the human left it. `null`: nothing to commit.
    pub message: Option<String>,
    /// [`WorkLineView::seen`]. Other code since: 409 `state_changed`.
    pub seen: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LeftView {
    /// What was done, or what stops it.
    pub text: String,
    /// A conflict: the message that asks an agent to solve it.
    pub solve: Option<String>,
}
