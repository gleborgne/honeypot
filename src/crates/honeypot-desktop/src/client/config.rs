//! Editing the root folder from the app: projects, `AGENTS.md`, agents, orchestrations and
//! learned permissions (service routes of `honeypot-service/src/api/config.rs`).
//!
//! Reads return the file's `hash`; a write sends it back. A write answers a [`WriteOutcome`]:
//! saved, refused because the file changed meanwhile ([`WriteOutcome::Conflict`]: read again,
//! merge, retry) or refused because the content is invalid ([`WriteOutcome::Invalid`], with the
//! diagnostics to show next to the fields or the lines). Other failures are [`ClientError`]s.
//!
//! The YAML files stay the source of truth. The structured drafts below carry the fields the
//! screens edit; every other key of the file travels untouched in `other`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use honeypot_core::ProjectId;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use super::http::{HttpClient, segment};
use super::mock::MockClient;
use super::{ClientError, ClientResult, api};

/// Agent templates offered by the service (labels: `ui.config.template.<id>`).
pub const AGENT_TEMPLATES: &[&str] = &["blank", "developer", "reviewer"];
/// Orchestration templates offered by the service.
pub const ORCHESTRATION_TEMPLATES: &[&str] = &["single-agent", "plan-then-build"];
/// Categories of a permission policy, in the order of the spec.
pub const PERMISSION_CATEGORIES: &[&str] = &[
    "edit_files",
    "run_commands",
    "network",
    "delete_files",
    "git_push",
];

// ---------------------------------------------------------------- DTOs

/// One repository of a project (`repos:` of `projet.yaml`).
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

/// The content of `projet.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectConfigDraft {
    pub name: String,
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

fn rules<'de, D: Deserializer<'de>>(d: D) -> Result<LearnedRules, D::Error> {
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

// ---------------------------------------------------------------- the trait

/// Root folder edits. A supertrait of [`super::ServiceClient`]. Methods block on the
/// network: call them off the UI thread. `project` is where a file **lives** for a creation,
/// and the project a name is **seen from** for the others.
pub trait ConfigClient {
    /// `projet.yaml` and `AGENTS.md` of a project of the root folder.
    fn project_config(&self, project: &ProjectId) -> ClientResult<ProjectConfigFile>;
    /// Creates `projets/<id>/` (id: a slug of the name when `None`) and adds the project.
    fn create_project(
        &self,
        id: Option<&str>,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<ProjectId>>;
    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<Saved>>;
    /// Writes `projet.yaml` from YAML text as typed (comments kept). Same outcomes as
    /// [`Self::save_project_config`]; a YAML error is an `Invalid` diagnostic with its line.
    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>>;
    /// Writes `AGENTS.md` (`hash`: `None` when it did not exist).
    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>>;
    /// Removes the project from HoneyPot; with `files`, also deletes `projets/<id>/`. The
    /// repositories are never touched.
    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()>;
    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<RepoStatus>>;
    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<LearnedPermissions>;
    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &RevokeRule,
    ) -> ClientResult<WriteOutcome<Saved>>;

    fn agent_file(&self, name: &str, project: Option<&ProjectId>) -> ClientResult<AgentFile>;
    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &NewAgentSource,
    ) -> ClientResult<WriteOutcome<Saved>>;
    /// The name cannot change (duplicate, then delete, to rename).
    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &AgentDraft,
    ) -> ClientResult<WriteOutcome<Saved>>;
    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome>;

    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<OrchestrationFile>;
    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &NewOrchestrationSource,
    ) -> ClientResult<WriteOutcome<Saved>>;
    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>>;
    /// Diagnostics of YAML text, nothing written (`name`: the orchestration being edited).
    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<ConfigDiagnostic>>;
    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome>;
}

/// Implements [`ConfigClient`] with every call failing as [`ClientError::Unavailable`]
/// (test doubles that only exercise the rest of the client).
#[cfg(test)]
macro_rules! unavailable_config_client {
    ($ty:ty) => {
        impl $crate::client::config::ConfigClient for $ty {
            fn project_config(
                &self,
                _: &ProjectId,
            ) -> ClientResult<$crate::client::config::ProjectConfigFile> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn create_project(
                &self,
                _: Option<&str>,
                _: &$crate::client::config::ProjectConfigDraft,
            ) -> ClientResult<$crate::client::config::WriteOutcome<ProjectId>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_project_config(
                &self,
                _: &ProjectId,
                _: &str,
                _: &$crate::client::config::ProjectConfigDraft,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_project_text(
                &self,
                _: &ProjectId,
                _: &str,
                _: &str,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_project_prompt(
                &self,
                _: &ProjectId,
                _: Option<&str>,
                _: &str,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn delete_project(&self, _: &ProjectId, _: bool) -> ClientResult<()> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn repos_status(
                &self,
                _: &ProjectId,
            ) -> ClientResult<Vec<$crate::client::config::RepoStatus>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn learned_permissions(
                &self,
                _: &ProjectId,
            ) -> ClientResult<$crate::client::config::LearnedPermissions> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn revoke_learned(
                &self,
                _: &ProjectId,
                _: &$crate::client::config::RevokeRule,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn agent_file(
                &self,
                _: &str,
                _: Option<&ProjectId>,
            ) -> ClientResult<$crate::client::config::AgentFile> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn create_agent(
                &self,
                _: Option<&ProjectId>,
                _: &$crate::client::config::NewAgentSource,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_agent(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: &str,
                _: &$crate::client::config::AgentDraft,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn delete_agent(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: bool,
            ) -> ClientResult<$crate::client::config::DeleteOutcome> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn orchestration_file(
                &self,
                _: &str,
                _: Option<&ProjectId>,
            ) -> ClientResult<$crate::client::config::OrchestrationFile> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn create_orchestration(
                &self,
                _: Option<&ProjectId>,
                _: &$crate::client::config::NewOrchestrationSource,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_orchestration(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: &str,
                _: &str,
            ) -> ClientResult<$crate::client::config::WriteOutcome<$crate::client::config::Saved>>
            {
                Err(ClientError::Unavailable("down".into()))
            }
            fn validate_orchestration(
                &self,
                _: Option<&ProjectId>,
                _: Option<&str>,
                _: &str,
            ) -> ClientResult<Vec<$crate::client::config::ConfigDiagnostic>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn delete_orchestration(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: bool,
            ) -> ClientResult<$crate::client::config::DeleteOutcome> {
                Err(ClientError::Unavailable("down".into()))
            }
        }
    };
}
#[cfg(test)]
pub(crate) use unavailable_config_client;

// ---------------------------------------------------------------- HTTP

/// `?project=..&lang=..` (and more pairs).
fn query(project: Option<&ProjectId>, extra: &[(&str, String)]) -> String {
    let mut pairs = vec![("lang", honeypot_i18n::current_locale())];
    if let Some(p) = project {
        pairs.push(("project", p.to_string()));
    }
    pairs.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    let joined: Vec<String> = pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={}", segment(&v)))
        .collect();
    format!("?{}", joined.join("&"))
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

/// Reads the answer to a write: saved, conflict, invalid, or an error.
fn outcome<T: DeserializeOwned>((status, text): (u16, String)) -> ClientResult<WriteOutcome<T>> {
    if (200..300).contains(&status) {
        return parse(&text).map(WriteOutcome::Saved);
    }
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let error = &body["error"];
    match error["code"].as_str() {
        Some("config_conflict") => Ok(WriteOutcome::Conflict {
            current_hash: error["current_hash"].as_str().map(str::to_owned),
        }),
        Some("invalid_config") => Ok(WriteOutcome::Invalid(
            serde_json::from_value(error["diagnostics"].clone()).unwrap_or_default(),
        )),
        _ => Err(api::error_from(status, &text)),
    }
}

fn delete_outcome((status, text): (u16, String)) -> ClientResult<DeleteOutcome> {
    if (200..300).contains(&status) {
        return Ok(DeleteOutcome::Deleted);
    }
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if body["error"]["code"] == "config_in_use" {
        return Ok(DeleteOutcome::InUse(
            serde_json::from_value(body["error"]["used_by"].clone()).unwrap_or_default(),
        ));
    }
    Err(api::error_from(status, &text))
}

fn ok_text((status, text): (u16, String)) -> ClientResult<String> {
    if (200..300).contains(&status) {
        Ok(text)
    } else {
        Err(api::error_from(status, &text))
    }
}

fn to_json<T: Serialize>(value: &T) -> ClientResult<Value> {
    serde_json::to_value(value).map_err(|e| ClientError::BadResponse(e.to_string()))
}

#[derive(Deserialize)]
struct Created {
    id: ProjectId,
}

impl ConfigClient for HttpClient {
    fn project_config(&self, project: &ProjectId) -> ClientResult<ProjectConfigFile> {
        let path = format!("/projects/{}/config", segment(project.as_str()));
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn create_project(
        &self,
        id: Option<&str>,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<ProjectId>> {
        let body = json!({ "id": id, "config": to_json(config)? });
        let path = format!("/projects{}", query(None, &[]));
        let created: WriteOutcome<Created> =
            outcome(self.send_raw(Method::POST, &path, Some(&body))?)?;
        Ok(match created {
            WriteOutcome::Saved(c) => WriteOutcome::Saved(c.id),
            WriteOutcome::Conflict { current_hash } => WriteOutcome::Conflict { current_hash },
            WriteOutcome::Invalid(d) => WriteOutcome::Invalid(d),
        })
    }

    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!(
            "/projects/{}/config{}",
            segment(project.as_str()),
            query(None, &[])
        );
        let body = json!({ "hash": hash, "config": to_json(config)? });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!(
            "/projects/{}/config{}",
            segment(project.as_str()),
            query(None, &[])
        );
        let body = json!({ "hash": hash, "text": text });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!("/projects/{}/prompt", segment(project.as_str()));
        let body = json!({ "hash": hash, "text": text });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()> {
        let path = format!("/projects/{}?files={files}", segment(project.as_str()));
        ok_text(self.send_raw(Method::DELETE, &path, None)?).map(|_| ())
    }

    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<RepoStatus>> {
        let path = format!("/projects/{}/repos/status", segment(project.as_str()));
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<LearnedPermissions> {
        let path = format!(
            "/projects/{}/learned-permissions",
            segment(project.as_str())
        );
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &RevokeRule,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut extra = Vec::new();
        if let Some(agent) = &rule.agent {
            extra.push(("agent", agent.clone()));
        }
        if let Some(pattern) = &rule.pattern {
            extra.push(("pattern", pattern.clone()));
        }
        let path = format!(
            "/projects/{}/learned-permissions/{}{}",
            segment(project.as_str()),
            segment(&rule.category),
            query(None, &extra)
        );
        outcome(self.send_raw(Method::DELETE, &path, None)?)
    }

    fn agent_file(&self, name: &str, project: Option<&ProjectId>) -> ClientResult<AgentFile> {
        let path = format!("/catalog/agents/{}{}", segment(name), query(project, &[]));
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &NewAgentSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut body = match source {
            NewAgentSource::Definition(def) => json!({ "definition": to_json(def)? }),
            NewAgentSource::Template { template, name } => {
                json!({ "template": template, "name": name })
            }
            NewAgentSource::Duplicate {
                from,
                from_project,
                name,
            } => json!({ "from": from, "from_project": from_project, "name": name }),
        };
        body["project"] = json!(project);
        let path = format!("/catalog/agents{}", query(None, &[]));
        outcome(self.send_raw(Method::POST, &path, Some(&body))?)
    }

    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &AgentDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!("/catalog/agents/{}{}", segment(name), query(project, &[]));
        let body = json!({ "hash": hash, "definition": to_json(definition)? });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let path = format!(
            "/catalog/agents/{}{}",
            segment(name),
            query(project, &[("force", force.to_string())])
        );
        delete_outcome(self.send_raw(Method::DELETE, &path, None)?)
    }

    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<OrchestrationFile> {
        let path = format!(
            "/catalog/orchestrations/{}{}",
            segment(name),
            query(project, &[])
        );
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &NewOrchestrationSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut body = match source {
            NewOrchestrationSource::Text(text) => json!({ "text": text }),
            NewOrchestrationSource::Template {
                template,
                name,
                agent,
            } => json!({ "template": template, "name": name, "agent": agent }),
            NewOrchestrationSource::Duplicate {
                from,
                from_project,
                name,
            } => json!({ "from": from, "from_project": from_project, "name": name }),
        };
        body["project"] = json!(project);
        let path = format!("/catalog/orchestrations{}", query(None, &[]));
        outcome(self.send_raw(Method::POST, &path, Some(&body))?)
    }

    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!(
            "/catalog/orchestrations/{}{}",
            segment(name),
            query(project, &[])
        );
        let body = json!({ "hash": hash, "text": text });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<ConfigDiagnostic>> {
        #[derive(Deserialize)]
        struct Checked {
            diagnostics: Vec<ConfigDiagnostic>,
        }
        let path = format!("/catalog/validate-orchestration{}", query(None, &[]));
        let body = json!({ "project": project, "name": name, "text": text });
        let checked: Checked = parse(&ok_text(self.send_raw(
            Method::POST,
            &path,
            Some(&body),
        )?)?)?;
        Ok(checked.diagnostics)
    }

    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let path = format!(
            "/catalog/orchestrations/{}{}",
            segment(name),
            query(project, &[("force", force.to_string())])
        );
        delete_outcome(self.send_raw(Method::DELETE, &path, None)?)
    }
}

// ---------------------------------------------------------------- mock

/// Root folder of the demo (`--mock`): the projects, agents and orchestrations of the mockups.
#[derive(Debug, Clone)]
pub struct MockConfig {
    projects: BTreeMap<ProjectId, (ProjectConfigDraft, String)>,
    /// (location, definition): `None` = root level.
    agents: Vec<(Option<ProjectId>, AgentDraft)>,
    /// (location, name, text).
    orchestrations: Vec<(Option<ProjectId>, String, String)>,
    learned: BTreeMap<ProjectId, LearnedRules>,
    /// Rules learned "for this agent everywhere": (agent, rules).
    agent_learned: Vec<(String, LearnedRules)>,
}

fn mock_hash(text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn agent_yaml(def: &AgentDraft) -> String {
    serde_yaml_ng::to_string(def).unwrap_or_else(|_| format!("name: {}\n", def.name))
}

fn project_yaml(config: &ProjectConfigDraft) -> String {
    let mut out = format!("name: {}\nrepos:\n", config.name);
    for repo in &config.repos {
        out.push_str(&format!(
            "  - name: {}\n    path: {}\n",
            repo.name, repo.path
        ));
        if let Some(setup) = &repo.setup {
            out.push_str(&format!("    setup: {setup}\n"));
        }
    }
    if let Some(max) = config.max_agents {
        out.push_str(&format!("max_agents: {max}\n"));
    }
    out
}

fn yaml_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("name:"))
        .map(|n| n.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|n| !n.is_empty())
}

fn mock_diagnostic(key: &str, message: &str, line: Option<u32>) -> ConfigDiagnostic {
    let mut args = BTreeMap::new();
    if key == "config.diag.read_error" {
        // Like the service: the reader's own text is the argument.
        args.insert("detail".to_owned(), message.to_owned());
    }
    ConfigDiagnostic {
        severity: DiagnosticSeverity::Error,
        key: key.into(),
        args,
        message: message.into(),
        path: PathBuf::from("orchestrations/new.yaml"),
        line,
        column: line.map(|_| 1),
    }
}

impl Default for MockConfig {
    fn default() -> Self {
        let repo = |name: &str, setup: &str| RepoDraft {
            name: name.into(),
            path: format!("~/code/{name}"),
            setup: Some(setup.into()),
            checks: [("test".to_owned(), "cargo test".to_owned())].into(),
        };
        let project = |name: &str, repos: Vec<RepoDraft>, prompt: &str| {
            (
                ProjectConfigDraft {
                    name: name.into(),
                    repos,
                    max_agents: Some(4),
                    other: Map::new(),
                },
                prompt.to_owned(),
            )
        };
        let agent = |name: &str, harness: &str, model: &str, instructions: &str| AgentDraft {
            name: name.into(),
            harness: harness.into(),
            model: Some(model.into()),
            effort: None,
            instructions: Some(instructions.into()),
            fallback: None,
            other: Map::new(),
        };
        let with = |mut def: AgentDraft, other: Value| {
            if let Value::Object(map) = other {
                def.other = map;
            }
            def
        };
        let mut analyste = with(
            agent(
                "analyste",
                "claude",
                "opus",
                "You read the code and write a short spec.\nYou never change a file.",
            ),
            json!({
                "skills": ["spec-writing"],
                "tools": {"allow": ["Read", "Grep", "Glob"]},
                "permissions": {"edit_files": "deny", "run_commands": ["git status*", "git diff*"]},
            }),
        );
        analyste.effort = Some("high".into());
        let mut relecteur = agent(
            "relecteur",
            "codex",
            "gpt-5",
            "You review the diff against the plan.",
        );
        relecteur.fallback = Some("analyste".into());
        let honeypot = ProjectId::from("honeypot");
        Self {
            projects: [
                (
                    honeypot.clone(),
                    project(
                        "HoneyPot",
                        vec![
                            repo("honeypot-core", "cargo fetch"),
                            repo("honeypot-ui", "cargo fetch"),
                        ],
                        "- Rust stable, no unsafe.\n- Run cargo fmt and cargo clippy before finishing a step.\n",
                    ),
                ),
                (
                    ProjectId::from("inwink-front"),
                    project(
                        "inwink front",
                        vec![repo("front", "npm ci"), repo("design-system", "npm ci")],
                        "",
                    ),
                ),
                (
                    ProjectId::from("api-events"),
                    project(
                        "API events",
                        vec![repo("api", "dotnet restore"), repo("workers", "dotnet restore")],
                        "",
                    ),
                ),
                (
                    ProjectId::from("api"),
                    project("API", vec![repo("api", "dotnet restore")], ""),
                ),
                (
                    ProjectId::from("site-web"),
                    project("Site web", vec![repo("site", "npm ci")], ""),
                ),
            ]
            .into(),
            agents: vec![
                (None, analyste),
                (None, agent("superviseur", "claude", "opus", "You split the plan and delegate.")),
                (None, relecteur),
                (None, agent("dev", "claude", "sonnet", "You implement the plan.")),
                (
                    None,
                    with(
                        agent(
                            "relecteur-securite-applications-mobiles-et-api-publiques",
                            "claude",
                            "opus",
                            "You look for security flaws in the mobile apps and the public API.",
                        ),
                        json!({"permissions": {"network": "ask", "git_push": "deny"}}),
                    ),
                ),
                (
                    Some(honeypot.clone()),
                    with(
                        agent("dev", "codex", "gpt-5", "You implement the plan."),
                        json!({
                            "skills": ["rust"],
                            "tools": {"deny": ["WebSearch"]},
                            "permissions": {"edit_files": "workspace", "run_commands": ["cargo *"]},
                            "user_settings": false,
                        }),
                    ),
                ),
            ],
            orchestrations: vec![
                (None, "feature-standard".into(), r#"# Feature workflow of the team.
# Spec, plan review, build with a supervisor, adversarial review, human review, then a PR.
name: feature-standard
description: For a new feature. A spec is written, you approve the plan, several agents code, a reviewer looks for flaws, you review, then a PR.
steps:
  - id: spec
    type: agent
    agent: analyste
    input: task.md
    output: plan.md
  - id: validation-plan
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
  - id: implementation
    type: supervised
    supervisor: superviseur
    allowed_agents: [dev]
    max_agents: 3
    input: plan.md
  - id: review
    type: orchestration
    use: review-adverse
  - id: relecture-humaine
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
    on_reject: { goto: implementation }
    rollback: true
  - id: push
    type: action
    action: git_push
  - id: pr
    type: action
    action: create_pr
"#.into()),
                (None, "review-adverse".into(), r#"name: review-adverse
description: A reviewer looks for flaws, a supervisor has them fixed, until the reviewer approves.
inputs: [plan]
outputs: [verdict, findings]
steps:
  - id: review-loop
    type: loop
    max_iterations: 3
    exit: any
    until:
      - verdict: { from: relecteur, equals: approved }
    steps:
      - id: relecteur
        type: agent
        agent: relecteur
        input: [plan, execution.diff]
        output: [findings, verdict]
      - id: correctif
        type: supervised
        supervisor: superviseur
        allowed_agents: [dev]
        input: findings
"#.into()),
                (None, "bugfix".into(), r#"name: bugfix
description: For a bug. An agent reproduces it with a test, fixes it, then you review.
steps:
  - id: reproduire
    type: agent
    agent: dev
    input: task.md
    output: repro.md
  - id: corriger
    type: agent
    agent: dev
    input: repro.md
  - id: tests
    type: action
    action: run_command
    command: cargo test
    on_error: { retry: 2 }
  - id: relecture-humaine
    type: human_gate
    kind: review
  - id: pr
    type: action
    action: create_pr
"#.into()),
                (
                    None,
                    "migration-progressive-des-services-historiques-vers-la-nouvelle-plateforme"
                        .into(),
                    r#"name: migration-progressive-des-services-historiques-vers-la-nouvelle-plateforme
description: Moves one legacy service at a time to the new platform, with a human checkpoint after every service and a rollback path when the contract tests fail.
steps:
  - id: inventaire-des-dependances-du-service
    type: agent
    agent: relecteur-securite-applications-mobiles-et-api-publiques
    input: task.md
    output: inventaire.md
  - id: validation
    type: human_gate
    kind: review
    show: inventaire.md
"#.into(),
                ),
                (Some(honeypot.clone()), "exploration".into(), r#"name: exploration
description: For a question. An agent searches, then writes a report. The code does not change.
steps:
  - id: recherche
    type: agent
    agent: analyste
    input: task.md
    output: notes.md
  - id: rapport
    type: agent
    agent: relecteur
    input: notes.md
    output: summary.md
  - id: lecture
    type: human_gate
    kind: question
    show: summary.md
"#.into()),
                (Some(honeypot.clone()), "surveiller-ci".into(), r#"name: surveiller-ci
description: After a PR. HoneyPot waits for the CI and starts an agent to fix it when it fails.
steps:
  - id: attendre-ci
    type: action
    action: wait_ci
    output: ci_logs
  - id: corriger-ci
    type: loop
    max_iterations: 3
    until:
      - command: cargo test
    steps:
      - id: correctif
        type: agent
        agent: dev
        input: ci_logs
  - id: prevenir
    type: action
    action: notify
"#.into()),
            ],
            learned: [(
                honeypot,
                [(
                    "run_commands".to_owned(),
                    RuleValue::Patterns(vec!["cargo test".into()]),
                )]
                .into(),
            )]
            .into(),
            agent_learned: vec![(
                "dev".to_owned(),
                [
                    (
                        "run_commands".to_owned(),
                        RuleValue::Patterns(vec![
                            "npm run lint".into(),
                            "cargo clippy --workspace --all-targets -- -D warnings".into(),
                        ]),
                    ),
                    ("network".to_owned(), RuleValue::Mode("allow".into())),
                ]
                .into(),
            )],
        }
    }
}

impl MockConfig {
    /// The file `name` seen from `project` (a project definition hides the root one).
    fn find<T>(
        items: &[(Option<ProjectId>, T)],
        project: Option<&ProjectId>,
        is: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        let local = project.and_then(|p| {
            items
                .iter()
                .position(|(loc, x)| loc.as_ref() == Some(p) && is(x))
        });
        local.or_else(|| items.iter().position(|(loc, x)| loc.is_none() && is(x)))
    }

    fn agent_index(&self, name: &str, project: Option<&ProjectId>) -> Option<usize> {
        Self::find(&self.agents, project, |a| a.name == name)
    }

    fn orchestration_index(&self, name: &str, project: Option<&ProjectId>) -> Option<usize> {
        let items: Vec<(Option<ProjectId>, String)> = self
            .orchestrations
            .iter()
            .map(|(l, n, _)| (l.clone(), n.clone()))
            .collect();
        Self::find(&items, project, |n| n == name)
    }

    fn file_path(location: Option<&ProjectId>, dir: &str, name: &str) -> PathBuf {
        let base = location.map_or_else(
            || "~/HoneyPot".to_owned(),
            |p| format!("~/HoneyPot/projets/{p}"),
        );
        PathBuf::from(format!("{base}/{dir}/{name}.yaml"))
    }

    fn agent_users(&self, name: &str) -> Vec<UsedBy> {
        // `agent: x`, `supervisor: x`, `allowed_agents: [x, y]`.
        let uses = |text: &str| {
            text.lines().any(|line| {
                let line = line.trim().trim_start_matches("- ");
                ["agent:", "supervisor:", "allowed_agents:"]
                    .iter()
                    .filter_map(|key| line.strip_prefix(key))
                    .any(|rest| {
                        rest.split([',', '[', ']'])
                            .any(|n| n.trim().trim_matches(['"', '\'']) == name)
                    })
            })
        };
        self.orchestrations
            .iter()
            .filter(|(_, _, text)| uses(text))
            .map(|(loc, n, _)| UsedBy {
                kind: UsedByKind::Orchestration,
                name: n.clone(),
                project: loc.clone(),
                path: Self::file_path(loc.as_ref(), "orchestrations", n),
            })
            .collect()
    }

    fn orchestration_users(&self, name: &str) -> Vec<UsedBy> {
        self.orchestrations
            .iter()
            .filter(|(_, n, text)| n != name && text.contains(&format!("use: {name}\n")))
            .map(|(loc, n, _)| UsedBy {
                kind: UsedByKind::Orchestration,
                name: n.clone(),
                project: loc.clone(),
                path: Self::file_path(loc.as_ref(), "orchestrations", n),
            })
            .collect()
    }

    fn check_text(&self, project: Option<&ProjectId>, text: &str) -> Vec<ConfigDiagnostic> {
        if yaml_name(text).is_none() {
            return vec![mock_diagnostic(
                "config.diag.read_error",
                "missing field `name`",
                Some(1),
            )];
        }
        let mut out = Vec::new();
        let mut step = String::new();
        for (n, line) in text.lines().enumerate() {
            let trimmed = line.trim().trim_start_matches("- ");
            if let Some(id) = trimmed.strip_prefix("id:") {
                step = id.trim().trim_matches(['"', '\'']).to_owned();
            }
            if let Some(agent) = trimmed.strip_prefix("agent:") {
                let agent = agent.trim();
                if self.agent_index(agent, project).is_none() {
                    let mut d = mock_diagnostic(
                        "config.diag.unknown_agent",
                        &format!("agent \"{agent}\" not found"),
                        u32::try_from(n + 1).ok(),
                    );
                    d.args.insert("name".into(), agent.into());
                    d.args.insert("id".into(), step.clone());
                    out.push(d);
                }
            }
        }
        if out.is_empty()
            && let Err(located) = honeypot_config::writer::parse_text::<
                honeypot_config::model::Orchestration,
            >(std::path::Path::new("orchestration.yaml"), text)
        {
            out.push(mock_diagnostic(
                "config.diag.read_error",
                &located
                    .diagnostic
                    .args
                    .iter()
                    .find(|(k, _)| *k == "detail")
                    .map_or_else(|| located.diagnostic.message(), |(_, v)| v.clone()),
                located.line.and_then(|l| u32::try_from(l).ok()),
            ));
        }
        out
    }

    /// The agents seen from `project` (a project file hides the root one of the same name).
    pub(super) fn agent_details(&self, project: Option<&ProjectId>) -> Vec<super::AgentDetail> {
        self.agents
            .iter()
            .filter(|(loc, def)| match loc {
                Some(p) => Some(p) == project,
                None => !project.is_some_and(|p| {
                    self.agents
                        .iter()
                        .any(|(l, d)| l.as_ref() == Some(p) && d.name == def.name)
                }),
            })
            .map(|(loc, def)| {
                let entry = api::ApiCatalogEntry {
                    name: def.name.clone(),
                    scope: if loc.is_some() { "project" } else { "root" }.into(),
                    path: Self::file_path(loc.as_ref(), "agents", &def.name)
                        .display()
                        .to_string(),
                    definition: serde_json::to_value(def).unwrap_or_default(),
                };
                api::agent_detail(&entry, &[])
            })
            .collect()
    }

    /// The orchestrations seen from `project`, or every file with `all`.
    pub(super) fn orchestration_summaries(
        &self,
        project: Option<&ProjectId>,
        all: bool,
    ) -> Vec<super::OrchestrationSummary> {
        self.orchestrations
            .iter()
            .filter(|(loc, name, _)| {
                all || match loc {
                    Some(p) => Some(p) == project,
                    None => !project.is_some_and(|p| {
                        self.orchestrations
                            .iter()
                            .any(|(l, n, _)| l.as_ref() == Some(p) && n == name)
                    }),
                }
            })
            .map(|(loc, name, text)| {
                let entry = api::ApiCatalogEntry {
                    name: name.clone(),
                    scope: if loc.is_some() { "project" } else { "root" }.into(),
                    path: Self::file_path(loc.as_ref(), "orchestrations", name)
                        .display()
                        .to_string(),
                    definition: serde_yaml_ng::from_str(text)
                        .unwrap_or_else(|_| json!({ "name": name })),
                };
                let valid = self.check_text(loc.as_ref(), text).is_empty();
                api::orchestration_summary(&entry, Some(text.clone()), valid)
            })
            .collect()
    }
}

fn saved(path: PathBuf, text: &str) -> Saved {
    Saved {
        path,
        hash: mock_hash(text),
        warnings: Vec::new(),
    }
}

impl MockClient {
    pub(super) fn config_state(&self) -> MutexGuard<'_, MockConfig> {
        self.config.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn agent_path(name: &str) -> PathBuf {
        MockConfig::file_path(None, "agents", name)
    }
}

/// Shared state of the mock's root folder.
pub type SharedMockConfig = Arc<Mutex<MockConfig>>;

impl ConfigClient for MockClient {
    fn project_config(&self, project: &ProjectId) -> ClientResult<ProjectConfigFile> {
        let s = self.config_state();
        let (config, prompt) = s
            .projects
            .get(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let text = project_yaml(config);
        Ok(ProjectConfigFile {
            id: project.clone(),
            path: PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml")),
            hash: mock_hash(&text),
            text,
            config: config.clone(),
            prompt: PromptFile {
                path: PathBuf::from(format!("~/HoneyPot/projets/{project}/AGENTS.md")),
                hash: Some(mock_hash(prompt)),
                text: prompt.clone(),
            },
        })
    }

    fn create_project(
        &self,
        id: Option<&str>,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<ProjectId>> {
        let id = ProjectId::from(id.map_or_else(|| slug(&config.name), str::to_owned));
        {
            let mut s = self.config_state();
            if s.projects.contains_key(&id) {
                return Err(ClientError::Api {
                    code: "config_exists".into(),
                    message: format!("{id} already exists"),
                });
            }
            if config.name.trim().is_empty() {
                return Ok(WriteOutcome::Invalid(vec![mock_diagnostic(
                    "config.diag.empty_field",
                    "\"name\" must not be empty",
                    None,
                )]));
            }
            s.projects
                .insert(id.clone(), (config.clone(), String::new()));
        }
        self.add_mock_project(&id);
        Ok(WriteOutcome::Saved(id))
    }

    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let entry = s
            .projects
            .get_mut(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let current = mock_hash(&project_yaml(&entry.0));
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        entry.0 = config.clone();
        let text = project_yaml(config);
        let path = PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml"));
        drop(s);
        self.notify_changed();
        Ok(WriteOutcome::Saved(saved(path, &text)))
    }

    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let config: ProjectConfigDraft = match serde_yaml_ng::from_str(text) {
            Ok(config) => config,
            Err(e) => {
                let line = e.location().and_then(|l| u32::try_from(l.line()).ok());
                let mut d = mock_diagnostic("config.diag.read_error", &e.to_string(), line);
                d.path = PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml"));
                return Ok(WriteOutcome::Invalid(vec![d]));
            }
        };
        if config.max_agents == Some(0) {
            let mut d = mock_diagnostic(
                "config.diag.max_agents_zero",
                "max_agents must be at least 1",
                None,
            );
            d.path = PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml"));
            return Ok(WriteOutcome::Invalid(vec![d]));
        }
        let mut s = self.config_state();
        let entry = s
            .projects
            .get_mut(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let current = mock_hash(&project_yaml(&entry.0));
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        entry.0 = config.clone();
        let path = PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml"));
        drop(s);
        self.notify_changed();
        Ok(WriteOutcome::Saved(saved(path, &project_yaml(&config))))
    }

    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let entry = s
            .projects
            .get_mut(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let current = mock_hash(&entry.1);
        if hash != Some(current.as_str()) {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        entry.1 = text.to_owned();
        let path = PathBuf::from(format!("~/HoneyPot/projets/{project}/AGENTS.md"));
        Ok(WriteOutcome::Saved(saved(path, text)))
    }

    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()> {
        super::ServiceClient::remove_project(self, project)?;
        if files {
            self.config_state().projects.remove(project);
        }
        Ok(())
    }

    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<RepoStatus>> {
        let s = self.config_state();
        let (config, _) = s
            .projects
            .get(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        Ok(config
            .repos
            .iter()
            .enumerate()
            .map(|(i, r)| RepoStatus {
                name: r.name.clone(),
                path: PathBuf::from(&r.path),
                exists: true,
                git: true,
                branch: Some("main".into()),
                dirty: Some(if i == 0 { 3 } else { 0 }),
                ahead: Some(u32::from(i == 0)),
                behind: Some(0),
            })
            .collect())
    }

    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<LearnedPermissions> {
        let s = self.config_state();
        if !s.projects.contains_key(project) {
            return Err(ClientError::NotFound(project.to_string()));
        }
        Ok(LearnedPermissions {
            project: ProjectLearned {
                path: PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml")),
                rules: s.learned.get(project).cloned().unwrap_or_default(),
            },
            agents: s
                .agent_learned
                .iter()
                .map(|(name, rules)| AgentLearned {
                    name: name.clone(),
                    project: None,
                    path: Self::agent_path(name),
                    rules: rules.clone(),
                })
                .collect(),
        })
    }

    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &RevokeRule,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let rules = match &rule.agent {
            Some(agent) => match s.agent_learned.iter_mut().find(|(n, _)| n == agent) {
                Some((_, rules)) => rules,
                None => {
                    return Err(ClientError::Api {
                        code: "unknown_rule".into(),
                        message: rule.category.clone(),
                    });
                }
            },
            None => s.learned.entry(project.clone()).or_default(),
        };
        let removed = match (rules.get_mut(&rule.category), &rule.pattern) {
            (None, _) => false,
            (Some(_), None) => rules.remove(&rule.category).is_some(),
            (Some(RuleValue::Patterns(list)), Some(p)) => {
                let before = list.len();
                list.retain(|x| x != p);
                let removed = list.len() != before;
                if list.is_empty() {
                    rules.remove(&rule.category);
                }
                removed
            }
            (Some(RuleValue::Mode(_)), Some(_)) => false,
        };
        if !removed {
            return Err(ClientError::Api {
                code: "unknown_rule".into(),
                message: rule.category.clone(),
            });
        }
        let path = PathBuf::from(format!("~/HoneyPot/projets/{project}/projet.yaml"));
        Ok(WriteOutcome::Saved(saved(path, &rule.category)))
    }

    fn agent_file(&self, name: &str, project: Option<&ProjectId>) -> ClientResult<AgentFile> {
        let s = self.config_state();
        let i = s
            .agent_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let (location, def) = &s.agents[i];
        let text = agent_yaml(def);
        Ok(ConfigItem {
            name: name.to_owned(),
            scope: if location.is_some() {
                ConfigScope::Project
            } else {
                ConfigScope::Root
            },
            project: location.clone(),
            path: MockConfig::file_path(location.as_ref(), "agents", name),
            hash: mock_hash(&text),
            text,
            definition: def.clone(),
            used_by: s.agent_users(name),
            tasks: Vec::new(),
        })
    }

    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &NewAgentSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let def = match source {
            NewAgentSource::Definition(def) => def.clone(),
            NewAgentSource::Template { name, .. } => AgentDraft {
                name: name.clone(),
                harness: "claude".into(),
                ..AgentDraft::default()
            },
            NewAgentSource::Duplicate {
                from,
                from_project,
                name,
            } => {
                let seen = from_project.as_ref().or(project);
                let i = s
                    .agent_index(from, seen)
                    .ok_or_else(|| ClientError::NotFound(from.clone()))?;
                AgentDraft {
                    name: name.clone(),
                    ..s.agents[i].1.clone()
                }
            }
        };
        if s.agents
            .iter()
            .any(|(loc, a)| loc.as_ref() == project && a.name == def.name)
        {
            return Err(ClientError::Api {
                code: "config_exists".into(),
                message: def.name,
            });
        }
        let text = agent_yaml(&def);
        let path = MockConfig::file_path(project, "agents", &def.name);
        s.agents.push((project.cloned(), def));
        Ok(WriteOutcome::Saved(saved(path, &text)))
    }

    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &AgentDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let i = s
            .agent_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let current = mock_hash(&agent_yaml(&s.agents[i].1));
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        let mut def = definition.clone();
        def.name = name.to_owned();
        let text = agent_yaml(&def);
        let path = MockConfig::file_path(s.agents[i].0.as_ref(), "agents", name);
        s.agents[i].1 = def;
        Ok(WriteOutcome::Saved(saved(path, &text)))
    }

    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let mut s = self.config_state();
        let i = s
            .agent_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let users = s.agent_users(name);
        if !users.is_empty() && !force {
            return Ok(DeleteOutcome::InUse(users));
        }
        s.agents.remove(i);
        Ok(DeleteOutcome::Deleted)
    }

    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<OrchestrationFile> {
        let s = self.config_state();
        let i = s
            .orchestration_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let (location, _, text) = &s.orchestrations[i];
        Ok(ConfigItem {
            name: name.to_owned(),
            scope: if location.is_some() {
                ConfigScope::Project
            } else {
                ConfigScope::Root
            },
            project: location.clone(),
            path: MockConfig::file_path(location.as_ref(), "orchestrations", name),
            hash: mock_hash(text),
            text: text.clone(),
            definition: json!({ "name": name }),
            used_by: s.orchestration_users(name),
            tasks: self.tasks_running(name),
        })
    }

    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &NewOrchestrationSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let text = match source {
            NewOrchestrationSource::Text(text) => text.clone(),
            NewOrchestrationSource::Template {
                template,
                name,
                agent,
            } => {
                let agent = agent.as_deref().unwrap_or("analyste");
                if template == "plan-then-build" {
                    format!(
                        "name: {name}\nsteps:\n  - id: plan\n    type: agent\n    agent: {agent}\n    input: task.md\n    output: plan.md\n  - id: plan-review\n    type: human_gate\n    kind: review\n    show: plan.md\n    on_reject: {{ goto: plan }}\n  - id: build\n    type: agent\n    agent: {agent}\n    input: plan.md\n"
                    )
                } else {
                    format!(
                        "name: {name}\nsteps:\n  - id: work\n    type: agent\n    agent: {agent}\n    input: task.md\n"
                    )
                }
            }
            NewOrchestrationSource::Duplicate {
                from,
                from_project,
                name,
            } => {
                let seen = from_project.as_ref().or(project);
                let i = s
                    .orchestration_index(from, seen)
                    .ok_or_else(|| ClientError::NotFound(from.clone()))?;
                s.orchestrations[i].2.replacen(
                    &format!("name: {from}"),
                    &format!("name: {name}"),
                    1,
                )
            }
        };
        let diagnostics = s.check_text(project, &text);
        if !diagnostics.is_empty() {
            return Ok(WriteOutcome::Invalid(diagnostics));
        }
        let name = yaml_name(&text).unwrap_or_default();
        if s.orchestrations
            .iter()
            .any(|(loc, n, _)| loc.as_ref() == project && *n == name)
        {
            return Err(ClientError::Api {
                code: "config_exists".into(),
                message: name,
            });
        }
        let path = MockConfig::file_path(project, "orchestrations", &name);
        let result = saved(path, &text);
        s.orchestrations.push((project.cloned(), name, text));
        Ok(WriteOutcome::Saved(result))
    }

    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let i = s
            .orchestration_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let current = mock_hash(&s.orchestrations[i].2);
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        let diagnostics = s.check_text(project, text);
        if !diagnostics.is_empty() {
            return Ok(WriteOutcome::Invalid(diagnostics));
        }
        let path = MockConfig::file_path(s.orchestrations[i].0.as_ref(), "orchestrations", name);
        s.orchestrations[i].2 = text.to_owned();
        Ok(WriteOutcome::Saved(saved(path, text)))
    }

    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        _name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<ConfigDiagnostic>> {
        Ok(self.config_state().check_text(project, text))
    }

    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let mut s = self.config_state();
        let i = s
            .orchestration_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let users = s.orchestration_users(name);
        if !users.is_empty() && !force {
            return Ok(DeleteOutcome::InUse(users));
        }
        s.orchestrations.remove(i);
        Ok(DeleteOutcome::Deleted)
    }
}

/// A folder name from a display name: `"My App"` → `"my-app"`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_outcomes_are_read_from_the_error_body() {
        let conflict = r#"{"error":{"code":"config_conflict","message":"x","current_hash":"abc"}}"#;
        assert_eq!(
            outcome::<Saved>((409, conflict.into())).unwrap(),
            WriteOutcome::Conflict {
                current_hash: Some("abc".into())
            }
        );
        let invalid = r#"{"error":{"code":"invalid_config","message":"x","diagnostics":[
            {"severity":"error","key":"config.diag.unknown_agent","args":{"name":"ghost"},
             "message":"agent \"ghost\" not found","path":"o.yaml","line":6,"column":5}]}}"#;
        let WriteOutcome::Invalid(diagnostics) = outcome::<Saved>((422, invalid.into())).unwrap()
        else {
            panic!("invalid expected");
        };
        assert_eq!(diagnostics[0].line, Some(6));
        assert_eq!(diagnostics[0].args["name"], "ghost");
        let other = r#"{"error":{"code":"config_exists","message":"x"}}"#;
        assert!(matches!(
            outcome::<Saved>((409, other.into())),
            Err(ClientError::Api { code, .. }) if code == "config_exists"
        ));
        let saved = r#"{"path":"a.yaml","hash":"h","warnings":[]}"#;
        assert!(matches!(
            outcome::<Saved>((200, saved.into())).unwrap(),
            WriteOutcome::Saved(Saved { hash, .. }) if hash == "h"
        ));
        let in_use = r#"{"error":{"code":"config_in_use","message":"x","used_by":[
            {"kind":"orchestration","name":"flow","project":null,"path":"o.yaml"}]}}"#;
        let DeleteOutcome::InUse(users) = delete_outcome((409, in_use.into())).unwrap() else {
            panic!("in use expected");
        };
        assert_eq!(users[0].kind, UsedByKind::Orchestration);
    }

    #[test]
    fn drafts_keep_unknown_keys() {
        let json = r#"{"name":"dev","harness":"claude","model":"opus","permissions":{"git_push":"deny"},"user_settings":true}"#;
        let draft: AgentDraft = serde_json::from_str(json).unwrap();
        assert_eq!(draft.model.as_deref(), Some("opus"));
        let back = serde_json::to_value(&draft).unwrap();
        assert_eq!(back["permissions"]["git_push"], "deny");
        assert_eq!(back["user_settings"], true);
        let learned: LearnedPermissions = serde_json::from_str(
            r#"{"project":{"path":"p","rules":{"run_commands":["npm test"],"network":null}},"agents":[]}"#,
        )
        .unwrap();
        assert_eq!(learned.project.rules.len(), 1);
    }

    #[test]
    fn mock_round_trip() {
        let mock = MockClient::new();
        let honeypot = ProjectId::from("honeypot");
        let file = mock.project_config(&honeypot).unwrap();
        let mut config = file.config.clone();
        config.max_agents = Some(2);
        assert!(matches!(
            mock.save_project_config(&honeypot, "stale", &config)
                .unwrap(),
            WriteOutcome::Conflict { .. }
        ));
        assert!(matches!(
            mock.save_project_config(&honeypot, &file.hash, &config)
                .unwrap(),
            WriteOutcome::Saved(_)
        ));

        // `dev` is used by `feature-standard`.
        let dev = mock.agent_file("dev", Some(&honeypot)).unwrap();
        assert_eq!(dev.scope, ConfigScope::Project);
        assert_eq!(dev.used_by[0].name, "feature-standard");
        assert!(matches!(
            mock.delete_agent("dev", Some(&honeypot), false).unwrap(),
            DeleteOutcome::InUse(_)
        ));

        let diagnostics = mock
            .validate_orchestration(None, None, "name: x\nsteps:\n  - id: a\n    agent: ghost\n")
            .unwrap();
        assert_eq!(diagnostics[0].line, Some(4));
        assert!(matches!(
            mock.create_orchestration(
                None,
                &NewOrchestrationSource::Template {
                    template: "single-agent".into(),
                    name: "quick".into(),
                    agent: None
                }
            )
            .unwrap(),
            WriteOutcome::Saved(_)
        ));
        let created = mock
            .create_project(
                None,
                &ProjectConfigDraft {
                    name: "Docs Site 2".into(),
                    ..ProjectConfigDraft::default()
                },
            )
            .unwrap();
        assert_eq!(created, WriteOutcome::Saved(ProjectId::from("docs-site-2")));
        let rules = mock.learned_permissions(&honeypot).unwrap();
        assert!(rules.project.rules.contains_key("run_commands"));
    }
}
