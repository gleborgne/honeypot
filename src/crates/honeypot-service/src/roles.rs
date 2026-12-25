//! What each role of a team runs on (spec §4 "A model per role"): the choice of the human when
//! its account can work now, else what the agent file says, and why.

use honeypot_core::roles::{RoleFallback, RoleModel, RoleModels, TeamRole};
use honeypot_store::MachineSettings;

use crate::core::Core;

/// What a role runs on now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RoleChoice {
    /// `None`: like the agent, its file decides.
    pub choice: Option<RoleModel>,
    /// The human chose something else, which cannot work now.
    pub fallback: Option<RoleFallback>,
}

/// The choices of this machine. A file that cannot be read has none.
pub(crate) fn chosen(core: &Core) -> RoleModels {
    match MachineSettings::load(&core.layout) {
        Ok(settings) => settings.roles,
        Err(e) => {
            tracing::warn!(error = %e, "the models of the roles are left aside");
            RoleModels::default()
        }
    }
}

/// What `role` runs on now, and why it is not what the human chose.
pub(crate) fn role_choice(core: &Core, role: TeamRole) -> RoleChoice {
    let Some(wanted) = chosen(core).get(role).cloned() else {
        return RoleChoice::default();
    };
    match refused(core, role, &wanted) {
        Some(fallback) => RoleChoice {
            choice: None,
            fallback: Some(fallback),
        },
        None => RoleChoice {
            choice: Some(wanted),
            fallback: None,
        },
    }
}

/// Why `role` cannot run on `wanted` now.
pub(crate) fn refused(core: &Core, role: TeamRole, wanted: &RoleModel) -> Option<RoleFallback> {
    core.unusable(wanted.harness).map(|reason| RoleFallback {
        role,
        wanted: wanted.clone(),
        reason,
    })
}
