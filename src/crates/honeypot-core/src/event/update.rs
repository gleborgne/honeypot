//! What an agent wants the human to know, without asking for anything.

use serde::{Deserialize, Serialize};

use crate::StepId;

/// What a [`TaskUpdate`] tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskUpdateKind {
    /// Something that counts is done.
    Milestone,
    /// Something the human should know about. It asks for no decision: a question does.
    Warning,
    /// Something learned on the way.
    Finding,
}

/// A note an agent also wrote for the human. It wakes nobody up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskUpdate {
    pub step: StepId,
    /// Running id of the author.
    pub agent: String,
    pub kind: TaskUpdateKind,
    /// The topic of the notes that holds it too.
    pub topic: String,
    pub text: String,
}
