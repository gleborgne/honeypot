//! The files of the root folder through the cache: what is written there is read again.

use super::*;

impl config::ConfigClient for CachedClient {
    fn project_config(&self, project: &ProjectId) -> ClientResult<config::ProjectConfigFile> {
        self.inner.project_config(project)
    }
    fn create_project(
        &self,
        id: Option<&str>,
        draft: &config::ProjectConfigDraft,
    ) -> ClientResult<config::WriteOutcome<ProjectId>> {
        self.wrote(self.inner.create_project(id, draft))
    }
    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        draft: &config::ProjectConfigDraft,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_project_config(project, hash, draft))
    }
    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_project_text(project, hash, text))
    }
    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_project_prompt(project, hash, text))
    }
    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()> {
        self.wrote(self.inner.delete_project(project, files))
    }
    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<config::RepoStatus>> {
        self.inner.repos_status(project)
    }
    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<config::LearnedPermissions> {
        self.inner.learned_permissions(project)
    }
    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &config::RevokeRule,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.revoke_learned(project, rule))
    }
    fn agent_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<config::AgentFile> {
        self.inner.agent_file(name, project)
    }
    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &config::NewAgentSource,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.create_agent(project, source))
    }
    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &config::AgentDraft,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_agent(name, project, hash, definition))
    }
    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<config::DeleteOutcome> {
        self.wrote(self.inner.delete_agent(name, project, force))
    }
    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<config::OrchestrationFile> {
        self.inner.orchestration_file(name, project)
    }
    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &config::NewOrchestrationSource,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.create_orchestration(project, source))
    }
    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_orchestration(name, project, hash, text))
    }
    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<config::ConfigDiagnostic>> {
        self.inner.validate_orchestration(project, name, text)
    }
    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<config::DeleteOutcome> {
        self.wrote(self.inner.delete_orchestration(name, project, force))
    }
}
