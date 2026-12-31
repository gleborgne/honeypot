//! The model of each role of a team (spec §4 "A model per role").

use honeypot_core::roles::{RoleFallback, RoleModel, TeamRole};
use serde::{Deserialize, Serialize};

/// One role, as the settings show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleView {
    pub role: TeamRole,
    /// `None`: like the agent, its file decides.
    #[serde(default)]
    pub choice: Option<RoleModel>,
    /// The choice cannot work now: the role runs as if there were none.
    #[serde(default)]
    pub fallback: Option<RoleFallback>,
    /// `None`: HoneyPot recommends nothing for the accounts it can use.
    #[serde(default)]
    pub recommended: Option<RoleModel>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolesView {
    /// Every role, in the order of the screen.
    pub roles: Vec<RoleView>,
    /// What the agents of the root folder and of its projects run on: the models to offer.
    #[serde(default)]
    pub models: Vec<RoleModel>,
}

impl RolesView {
    pub fn role(&self, role: TeamRole) -> Option<&RoleView> {
        self.roles.iter().find(|r| r.role == role)
    }
}
