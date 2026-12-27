//! What "Handle all" goes through: the requests, and the tasks that stopped without one.

use serde::Serialize;
use ts_rs::TS;

/// One thing to handle. Several may be of the same task.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TurnView {
    pub task: String,
    /// One of `BoardView::requests`; `None`: the task itself, one of `BoardView::stopped`.
    pub request: Option<String>,
    /// The task does not go on without the human. `false`: it waits, and holds up nothing.
    pub holds: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StoppedKind {
    Failed,
    /// Cut short, or paused: it can go on.
    Interrupted,
    /// Anything else to look at, such as work that is done.
    Look,
}

/// A task of "Your turn" that asks nothing a phone can answer.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StoppedCard {
    pub task: String,
    pub title: String,
    pub project: Option<String>,
    pub kind: StoppedKind,
    pub sentence: String,
    pub when: String,
    /// Sent back with [`super::ControlBody`].
    pub execution: Option<String>,
    pub can_resume: bool,
}
