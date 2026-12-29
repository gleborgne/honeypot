//! What a tool call returns.

use std::collections::BTreeMap;
use std::path::PathBuf;

use honeypot_core::models::HarnessModels;
use honeypot_core::{HarnessKind, HumanAnswer, PermissionDecision};
use serde::{Deserialize, Serialize};

use crate::documents::{DocumentBrief, DocumentExcerpt, Published};

use super::{AgentId, AgentInfo, AgentMail, AgentStatus, CheckResult, ProfileInfo, SubAgentResult};

/// What `integrate_worktree` did in one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RepoMerge {
    Merged {
        commit: String,
    },
    /// There was nothing to merge.
    UpToDate,
    /// Nothing changed in this repository: these files need a human or an agent.
    Conflict {
        files: Vec<String>,
    },
}

impl RepoMerge {
    pub fn is_done(&self) -> bool {
        !matches!(self, Self::Conflict { .. })
    }
}

/// An item `update_items` did not change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedItem {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolResponse {
    /// Nothing to return.
    Ok,
    ProgressIgnored,
    HumanAnswer {
        answer: HumanAnswer,
    },
    Permission {
        decision: PermissionDecision,
    },
    Check(CheckResult),
    Published(Published),
    Documents {
        documents: Vec<DocumentBrief>,
    },
    Document(DocumentExcerpt),
    Notes {
        content: String,
    },
    /// What a tool on the tasks or the settings says.
    Facts {
        facts: serde_json::Value,
    },
    /// What `update_items` changed, and what it refused.
    ItemsUpdated {
        updated: Vec<String>,
        refused: Vec<RefusedItem>,
    },
    Messages {
        messages: Vec<AgentMail>,
    },
    MessageSent {
        recipients: Vec<AgentId>,
        /// Id of the message, when it has one reader.
        #[serde(default)]
        id: Option<String>,
        /// The answer the caller waited for. It did not wait, or it did not come: nothing.
        #[serde(default)]
        answer: Option<AgentMail>,
        /// What its author has to know: its reader had finished, and works again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    Agents {
        agents: Vec<AgentInfo>,
        /// Profiles the caller can create agents from.
        #[serde(default)]
        available: Vec<ProfileInfo>,
        /// Harnesses it can choose instead of that of the profile. Empty: it cannot choose.
        #[serde(default)]
        harnesses: Vec<HarnessKind>,
        /// What the harness it asked about offers.
        #[serde(default)]
        models: Option<HarnessModels>,
    },
    Claimed {
        /// Other agents that announced the same file (indicative, not a lock).
        also_claimed_by: Vec<AgentId>,
    },
    Spawned {
        agent: AgentId,
        /// The agent already existed (same `key`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
        /// Named worktree it works in, and its branch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        /// Other agents work in the same files.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    Integrated {
        /// Everything is merged and the worktree is gone.
        integrated: bool,
        branch: String,
        repos: BTreeMap<String, RepoMerge>,
        /// What the agent does next, when it is not over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        advice: Option<String>,
    },
    Worktree {
        name: String,
        branch: String,
        /// The run already had it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
        /// Folder of each repository.
        repos: BTreeMap<String, PathBuf>,
    },
    AgentResult {
        status: AgentStatus,
        result: Option<SubAgentResult>,
    },
    Stopped {
        agents: Vec<AgentId>,
    },
    Waited {
        results: Vec<SubAgentResult>,
        /// Other agents of the caller that failed meanwhile. Not empty: the wait was cut
        /// short, `results` may lack some agents.
        #[serde(default)]
        failed: Vec<SubAgentResult>,
        /// Other agents expect something of the caller. Not empty: the wait was cut short.
        #[serde(default)]
        requests: Vec<AgentMail>,
        /// The agents waited for whose result the caller does not have yet.
        #[serde(default)]
        remaining: Vec<AgentId>,
    },
    ArtifactWritten {
        name: String,
        path: String,
        /// The document of the task it became (Markdown and prose).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Published>,
        /// Under which name, when it is not the one the agent gave.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// Why it did not become one. The artifact itself is written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    RunStarted {
        run: AgentId,
        orchestration: String,
        /// The same in every repository of the run.
        branch: String,
        /// The caller's run already had it (same `key`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
    },
}
