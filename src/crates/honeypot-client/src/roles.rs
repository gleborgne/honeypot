//! The model of each role of a team (`GET /roles`, `PUT /roles/{role}`), a part of the machine
//! settings (spec §4 "A model per role"). Like the other settings, the cache does not keep them.

pub use honeypot_api::roles::{RoleView, RolesView};
use honeypot_core::roles::{RoleModel, TeamRole};
use reqwest::Method;
use serde_json::json;

use super::cache::CachedClient;
use super::http::HttpClient;
use super::{ClientError, ClientResult};

pub trait RolesClient {
    /// `None` when the service is older than the roles.
    fn roles(&self) -> ClientResult<Option<RolesView>> {
        Ok(None)
    }
    /// Saved at once. `None`: like the agent.
    fn choose_role(&self, role: TeamRole, model: Option<&RoleModel>) -> ClientResult<RolesView> {
        let _ = (role, model);
        Err(ClientError::NotFound("roles".into()))
    }
}

/// The name of a role in the path.
fn path_name(role: TeamRole) -> String {
    json!(role).as_str().unwrap_or_default().to_owned()
}

impl RolesClient for HttpClient {
    fn roles(&self) -> ClientResult<Option<RolesView>> {
        self.get_if_known("/roles")
    }

    fn choose_role(&self, role: TeamRole, model: Option<&RoleModel>) -> ClientResult<RolesView> {
        let path = format!("/roles/{}", path_name(role));
        let text = self.send(Method::PUT, &path, Some(&json!(model)))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }
}

impl RolesClient for CachedClient {
    fn roles(&self) -> ClientResult<Option<RolesView>> {
        self.inner().roles()
    }

    /// The reviewer the tasks offer may change: everything is read again.
    fn choose_role(&self, role: TeamRole, model: Option<&RoleModel>) -> ClientResult<RolesView> {
        self.wrote(self.inner().choose_role(role, model))
    }
}
