//! What an execution journal says of one agent.

use serde::{Deserialize, Serialize};

use super::super::AgentPulse;
use crate::{AgentRole, AgentRunStatus, HarnessKind, Progress, StepId};

/// An agent of the execution: its step, definition name and scheduler status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTrack {
    pub step: StepId,
    /// Agent definition name (`dev`).
    pub name: String,
    /// Short name its parent gave it, else the one it took.
    #[serde(default)]
    pub label: Option<String>,
    pub role: AgentRole,
    #[serde(default)]
    pub repo: Option<String>,
    /// Running id of the agent that created it.
    #[serde(default)]
    pub parent: Option<String>,
    /// Named worktree it works in (`None`: the workspace of the run).
    #[serde(default)]
    pub worktree: Option<String>,
    /// Created for one piece of work: once it succeeds, it leaves the lists.
    #[serde(default)]
    pub worker: bool,
    /// What runs it, once known: a session started, or its parent chose it.
    #[serde(default)]
    pub harness: Option<HarnessKind>,
    pub status: AgentRunStatus,
    /// Its last report.
    #[serde(default)]
    pub progress: Option<Progress>,
    /// The one of before the last message, until this turn has its own or ends without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier_plan: Option<Progress>,
    /// What it does, as its events show it.
    #[serde(default)]
    pub pulse: AgentPulse,
}
