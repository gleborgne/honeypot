//! The data the tools read and write: agents, mail, verdicts, results.

use std::fmt;

use honeypot_core::agent_review::Remark;
use honeypot_core::review_guide::PointVerdict;
use honeypot_core::{AgentMailSent, ExecutionId, HandBack, HarnessKind, Progress, StepId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{AgentStatus, Role, ToolError};

/// Identifier of one agent run inside an execution (`dev-3`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentId(String);

impl AgentId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for AgentId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for AgentId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Who calls a tool.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Caller {
    pub execution: ExecutionId,
    pub agent: AgentId,
}

/// What `list_agents` shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: AgentId,
    pub name: String,
    pub step: StepId,
    pub role: Role,
    pub status: AgentStatus,
    pub repo: Option<String>,
    /// The agent that created it.
    pub parent: Option<AgentId>,
    /// Short name its parent gave it, else the one it took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Named worktree it works in. Absent: the workspace of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Created for one piece of work: once it succeeds, it leaves the lists.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worker: bool,
    /// Where it is in its work, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
}

impl AgentInfo {
    /// `name` is its name, or its label.
    pub fn is_called(&self, name: &str) -> bool {
        self.name == name || self.label.as_deref() == Some(name)
    }
}

/// A profile an agent can create agents from, with what it runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub name: String,
    pub harness: HarnessKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// A direct message between agents of one execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMail {
    #[serde(flatten)]
    pub mail: AgentMailSent,
    pub sent_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    ChangesRequested,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::ChangesRequested => "changes_requested",
        }
    }
}

/// Verdict on one success criterion of the task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionVerdict {
    /// Its place in the task, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// Its text; that of the task when it has an `id`.
    #[serde(default)]
    pub criterion: String,
    pub met: bool,
    #[serde(default)]
    pub comment: Option<String>,
    /// The points of the human that serve it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<u64>,
}

impl CriterionVerdict {
    /// Takes the text of the criterion the agent gave by its number.
    pub(super) fn named_by(&mut self, criteria: &[String]) -> Result<(), ToolError> {
        let Some(id) = self.id else {
            return Ok(());
        };
        let known = (id as usize).checked_sub(1).and_then(|i| criteria.get(i));
        let text = known.ok_or_else(|| {
            ToolError::invalid(match criteria.len() {
                0 => "this task has no success criterion: leave `criteria` out".to_owned(),
                last => format!("no success criterion {id}: they go from 1 to {last}"),
            })
        })?;
        self.criterion.clone_from(text);
        Ok(())
    }
}

/// Content of the `verdict` artifact written by `submit_verdict`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRecord {
    pub verdict: Verdict,
    #[serde(default)]
    pub points: Vec<String>,
    #[serde(default)]
    pub criteria: Vec<CriterionVerdict>,
    /// What the agent thinks of the points of the human. Never the opinion of the human.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<PointVerdict>,
    /// What is wrong, the gravest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<Remark>,
    /// Name of the agent that gave it.
    pub agent: String,
    /// Step (journal id) and local id of the step, as written in its YAML.
    pub step: StepId,
    pub step_local: String,
}

/// Result of an agent, or of a run (whose id stands for the agent id), returned by
/// `wait_agent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubAgentResult {
    pub agent: AgentId,
    pub name: String,
    pub succeeded: bool,
    /// Last complete message of the agent.
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// What it handed back in a few lines, with what HoneyPot saw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_back: Option<HandBack>,
}

impl SubAgentResult {
    pub(crate) fn failed(agent: AgentId, name: String, error: String) -> Self {
        Self {
            agent,
            name,
            succeeded: false,
            message: None,
            error: Some(error),
            hand_back: None,
        }
    }
}

/// Result of `run_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub repo: String,
    pub check: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub success: bool,
    /// Last lines of stdout + stderr.
    pub output: String,
}

/// A task proposed by an agent (`propose_task`), for the inbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProposal {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    pub proposed_by: String,
    pub step: StepId,
}
