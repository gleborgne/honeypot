//! A [`ConfigClient`](super::ConfigClient) that always fails, for test doubles.

/// Implements [`ConfigClient`] with every call failing as [`ClientError::Unavailable`]
/// (test doubles that only exercise the rest of the client).
#[cfg(test)]
macro_rules! unavailable_config_client {
    ($ty:ty) => {
        impl $crate::config::ConfigClient for $ty {
            fn project_config(
                &self,
                _: &ProjectId,
            ) -> ClientResult<$crate::config::ProjectConfigFile> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn create_project(
                &self,
                _: Option<&str>,
                _: &$crate::config::ProjectConfigDraft,
            ) -> ClientResult<$crate::config::WriteOutcome<ProjectId>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_project_config(
                &self,
                _: &ProjectId,
                _: &str,
                _: &$crate::config::ProjectConfigDraft,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_project_text(
                &self,
                _: &ProjectId,
                _: &str,
                _: &str,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_project_prompt(
                &self,
                _: &ProjectId,
                _: Option<&str>,
                _: &str,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn delete_project(&self, _: &ProjectId, _: bool) -> ClientResult<()> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn repos_status(&self, _: &ProjectId) -> ClientResult<Vec<$crate::config::RepoStatus>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn learned_permissions(
                &self,
                _: &ProjectId,
            ) -> ClientResult<$crate::config::LearnedPermissions> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn revoke_learned(
                &self,
                _: &ProjectId,
                _: &$crate::config::RevokeRule,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn agent_file(
                &self,
                _: &str,
                _: Option<&ProjectId>,
            ) -> ClientResult<$crate::config::AgentFile> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn create_agent(
                &self,
                _: Option<&ProjectId>,
                _: &$crate::config::NewAgentSource,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_agent(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: &str,
                _: &$crate::config::AgentDraft,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn delete_agent(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: bool,
            ) -> ClientResult<$crate::config::DeleteOutcome> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn orchestration_file(
                &self,
                _: &str,
                _: Option<&ProjectId>,
            ) -> ClientResult<$crate::config::OrchestrationFile> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn create_orchestration(
                &self,
                _: Option<&ProjectId>,
                _: &$crate::config::NewOrchestrationSource,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn save_orchestration(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: &str,
                _: &str,
            ) -> ClientResult<$crate::config::WriteOutcome<$crate::config::Saved>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn validate_orchestration(
                &self,
                _: Option<&ProjectId>,
                _: Option<&str>,
                _: &str,
            ) -> ClientResult<Vec<$crate::config::ConfigDiagnostic>> {
                Err(ClientError::Unavailable("down".into()))
            }
            fn delete_orchestration(
                &self,
                _: &str,
                _: Option<&ProjectId>,
                _: bool,
            ) -> ClientResult<$crate::config::DeleteOutcome> {
                Err(ClientError::Unavailable("down".into()))
            }
        }
    };
}
#[cfg(test)]
pub(crate) use unavailable_config_client;
