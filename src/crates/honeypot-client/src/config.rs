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

use honeypot_core::ProjectId;

use super::ClientResult;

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

mod http;
#[cfg(any(test, feature = "mock"))]
mod mock;
mod types;
mod unavailable;

#[cfg(any(test, feature = "mock"))]
pub use mock::{MockConfig, SharedMockConfig};
pub use types::{
    AgentDraft, AgentFile, AgentLearned, ConfigDiagnostic, ConfigItem, ConfigScope, DeleteOutcome,
    DiagnosticSeverity, LearnedPermissions, LearnedRules, NewAgentSource, NewOrchestrationSource,
    OrchestrationFile, ProjectConfigDraft, ProjectConfigFile, ProjectLearned, PromptFile,
    RepoDraft, RepoStatus, RevokeRule, RuleValue, Saved, TaskUse, UsedBy, UsedByKind, WriteOutcome,
};

#[cfg(test)]
pub(crate) use unavailable::unavailable_config_client;

/// Root folder edits. A supertrait of [`super::ServiceClient`]. Methods block on the
/// network: call them off the UI thread. `project` is where a file **lives** for a creation,
/// and the project a name is **seen from** for the others.
pub trait ConfigClient {
    /// `project.yaml` and `AGENTS.md` of a project of the root folder.
    fn project_config(&self, project: &ProjectId) -> ClientResult<ProjectConfigFile>;
    /// Creates `projects/<id>/` (id: a slug of the name when `None`) and adds the project.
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
    /// Writes `project.yaml` from YAML text as typed (comments kept). Same outcomes as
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
    /// Removes the project from HoneyPot; with `files`, also deletes `projects/<id>/`. The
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

#[cfg(test)]
use super::ClientError;
#[cfg(test)]
use super::mock::MockClient;
#[cfg(test)]
use http::{delete_outcome, outcome};

#[cfg(test)]
mod tests;
