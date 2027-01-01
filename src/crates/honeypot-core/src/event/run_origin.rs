//! Who started a run that the human did not start.

use serde::{Deserialize, Serialize};

use crate::ExecutionId;

/// Who started a run that the human did not start: a supervisor, with `start_run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOrigin {
    /// The run of the agent.
    pub execution: ExecutionId,
    /// The agent run (`lead-1`).
    pub agent: String,
    /// The name the agent gave it, unique in its run: asking twice never starts two runs.
    pub key: String,
    pub title: String,
    /// What the agent asked for: the statement of the run.
    pub prompt: String,
}
