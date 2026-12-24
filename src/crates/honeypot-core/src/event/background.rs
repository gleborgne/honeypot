//! Commands an agent leaves running while it does something else.

use serde::{Deserialize, Serialize};

use crate::StepId;

/// What runs in the background.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundKind {
    #[default]
    Command,
    /// An agent the harness started by itself, unknown to HoneyPot.
    Agent,
}

impl BackgroundKind {
    fn is_command(&self) -> bool {
        *self == Self::Command
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundStatus {
    Running,
    Done,
    Failed,
    /// Stopped before its end.
    Stopped,
}

/// A background command, as its harness tells about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundCommand {
    /// Given by the harness, unique in the conversation.
    pub id: String,
    #[serde(default, skip_serializing_if = "BackgroundKind::is_command")]
    pub kind: BackgroundKind,
    /// What it does, in the words of the agent.
    #[serde(default)]
    pub description: String,
    pub status: BackgroundStatus,
}

/// A background command of an agent started or ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundCommandChanged {
    pub step: StepId,
    /// Running id of the agent.
    pub agent: String,
    pub command: BackgroundCommand,
}
