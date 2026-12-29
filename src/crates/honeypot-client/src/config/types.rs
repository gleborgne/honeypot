//! The files of the root folder as the screens edit them, and the results of a write.

use honeypot_core::ProjectId;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// One repository of a project (`repos:` of `project.yaml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoDraft {
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// Named check commands (`test: npm test`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<String, String>,
}

/// The content of `project.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectConfigDraft {
    pub name: String,
    /// What the project is for, in one or two sentences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub repos: Vec<RepoDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_agents: Option<u32>,
    /// `permissions`, `agents` overrides, `learned_permissions`: kept as they are.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The project's `AGENTS.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct PromptFile {
    pub path: PathBuf,
    /// `None` when the file does not exist yet.
    pub hash: Option<String>,
    pub text: String,
}

/// `GET /projects/{p}/config`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ProjectConfigFile {
    pub id: ProjectId,
    pub path: PathBuf,
    pub hash: String,
    /// The raw YAML.
    pub text: String,
    pub config: ProjectConfigDraft,
    pub prompt: PromptFile,
}

/// An agent definition (an agent YAML file).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentDraft {
    pub name: String,
    /// `claude`, `codex`, `antigravity`…
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `low`, `medium`, `high`, `max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// `skills`, `tools`, `permissions`, `mcp_servers`…: kept as they are.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// Where a file lives: the root folder, or a project (its definitions hide the root ones).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigScope {
    Root,
    Project,
}

/// What uses an agent or an orchestration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsedByKind {
    Orchestration,
    Agent,
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UsedBy {
    pub kind: UsedByKind,
    pub name: String,
    pub project: Option<ProjectId>,
    pub path: PathBuf,
}

/// An open task that runs an orchestration (its latest execution, or a planned launch).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskUse {
    pub project: ProjectId,
    pub id: String,
    pub title: String,
}

/// An agent or orchestration file as read: `definition` is the parsed form.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ConfigItem<T> {
    pub name: String,
    pub scope: ConfigScope,
    /// Project the file lives in, `None` at the root level.
    pub project: Option<ProjectId>,
    pub path: PathBuf,
    pub hash: String,
    /// The raw YAML (what the orchestration editor shows).
    pub text: String,
    pub definition: T,
    pub used_by: Vec<UsedBy>,
    /// The open tasks that run it (orchestrations only).
    #[serde(default)]
    pub tasks: Vec<TaskUse>,
}

pub type AgentFile = ConfigItem<AgentDraft>;
/// The parsed orchestration is informative (the editor works on the text).
pub type OrchestrationFile = ConfigItem<Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

/// A problem found in a file, already translated (`message`) in the app's language.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConfigDiagnostic {
    pub severity: DiagnosticSeverity,
    pub key: String,
    #[serde(default)]
    pub args: BTreeMap<String, String>,
    pub message: String,
    pub path: PathBuf,
    /// 1-based position in the text, when known.
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
}

impl ConfigDiagnostic {
    /// The problem in the app's language, rendered from `key` and `args` (the service's
    /// `message` only when the key is unknown to this app's catalogue).
    pub fn text(&self) -> String {
        let args: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        let locale = honeypot_i18n::current_locale();
        let text = honeypot_config::loader::diagnostic_text(&locale, &self.key, &args);
        if text == self.key || text.contains("%{") {
            self.message.clone()
        } else {
            text
        }
    }
}

/// A file written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Saved {
    pub path: PathBuf,
    /// Hash of the new content: the `hash` of the next write.
    pub hash: String,
    #[serde(default)]
    pub warnings: Vec<ConfigDiagnostic>,
}

/// The answer to a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome<T> {
    Saved(T),
    /// The file changed since it was read (`None`: it is gone). Nothing was written.
    Conflict {
        current_hash: Option<String>,
    },
    /// The content does not validate. Nothing was written.
    Invalid(Vec<ConfigDiagnostic>),
}

/// The answer to a delete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    /// Refused: still used by these files (delete again with `force` to go on).
    InUse(Vec<UsedBy>),
}

/// State of one repository of a project (`git status`, read-only).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoStatus {
    pub name: String,
    pub path: PathBuf,
    pub exists: bool,
    pub git: bool,
    pub branch: Option<String>,
    /// Changed, staged and untracked files.
    pub dirty: Option<usize>,
    /// Commits ahead of / behind the upstream (`None` without an upstream).
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
}

/// One learned rule: a mode (`allow`, `ask`, `deny`, `workspace`) or allowed patterns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RuleValue {
    Mode(String),
    Patterns(Vec<String>),
}

/// Learned rules by category (`run_commands` → `["npm test"]`).
pub type LearnedRules = BTreeMap<String, RuleValue>;

pub(super) fn rules<'de, D: Deserializer<'de>>(d: D) -> Result<LearnedRules, D::Error> {
    let raw: BTreeMap<String, Option<RuleValue>> = Option::deserialize(d)?.unwrap_or_default();
    Ok(raw.into_iter().filter_map(|(k, v)| Some((k, v?))).collect())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ProjectLearned {
    pub path: PathBuf,
    #[serde(deserialize_with = "rules")]
    pub rules: LearnedRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentLearned {
    pub name: String,
    pub project: Option<ProjectId>,
    pub path: PathBuf,
    #[serde(deserialize_with = "rules")]
    pub rules: LearnedRules,
}

/// "Always allow" answers remembered for a project and for the agents it sees.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct LearnedPermissions {
    pub project: ProjectLearned,
    pub agents: Vec<AgentLearned>,
}

/// A learned rule to revoke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokeRule {
    /// One of [`PERMISSION_CATEGORIES`].
    pub category: String,
    /// One pattern of the list; `None` = the whole category.
    pub pattern: Option<String>,
    /// The agent's rule (seen from the project); `None` = the project's rule.
    pub agent: Option<String>,
}

/// How a new agent is made.
#[derive(Debug, Clone, PartialEq)]
pub enum NewAgentSource {
    Definition(AgentDraft),
    Template {
        template: String,
        name: String,
    },
    Duplicate {
        from: String,
        from_project: Option<ProjectId>,
        name: String,
    },
}

/// How a new orchestration is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewOrchestrationSource {
    /// Raw YAML (its `name` is the orchestration's name).
    Text(String),
    Template {
        template: String,
        name: String,
        /// Agent of the template's steps (default: the first agent visible).
        agent: Option<String>,
    },
    Duplicate {
        from: String,
        from_project: Option<ProjectId>,
        name: String,
    },
}
