//! The steps of a task.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StepState {
    Done,
    Running,
    /// Nothing happens there before the human answers.
    Waiting,
    /// Started, and left there: the run was paused or cut short.
    Stopped,
    Todo,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StepRow {
    pub title: String,
    pub detail: String,
    pub state: StepState,
}
