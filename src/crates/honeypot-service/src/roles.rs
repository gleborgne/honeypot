//! What each role of a team runs on (spec §4 "A model per role"): the choice of the human when
//! its account can work now, else what the agent file says, and why.

use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::roles::{FallbackReason, RoleFallback, RoleModel, RoleModels, TeamRole};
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

impl RoleChoice {
    /// The same for the profile `agent`, whose limits on the tools hold on its own harness only.
    pub(crate) fn for_agent(self, role: TeamRole, agent: &ResolvedAgent) -> Self {
        let moved = |c: &RoleModel| c.harness != agent.harness && !agent.tools.is_empty();
        match self.choice {
            Some(wanted) if moved(&wanted) => Self {
                choice: None,
                fallback: Some(RoleFallback {
                    role,
                    wanted,
                    reason: FallbackReason::ToolLimits,
                }),
            },
            _ => self,
        }
    }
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

#[cfg(test)]
mod tests {
    use honeypot_config::model::ToolSelection;
    use honeypot_config::review_run::built_in_reviewer;
    use honeypot_core::HarnessKind;

    use super::*;

    #[test]
    fn an_agent_with_limited_tools_stays_on_its_harness() {
        let on = |harness| RoleChoice {
            choice: Some(RoleModel {
                harness,
                model: None,
                effort: None,
            }),
            fallback: None,
        };
        let mut agent = built_in_reviewer(HarnessKind::Claude);
        agent.tools = ToolSelection::default();
        let (codex, claude) = (on(HarnessKind::Codex), on(HarnessKind::Claude));
        let role = TeamRole::Developer;
        assert_eq!(codex.clone().for_agent(role, &agent), codex);

        agent.tools.allow = Some(vec!["Read".into()]);
        assert_eq!(claude.clone().for_agent(role, &agent), claude);
        let aside = codex.for_agent(role, &agent);
        assert_eq!(aside.choice, None);
        let fallback = aside.fallback.unwrap();
        assert_eq!(fallback.reason, FallbackReason::ToolLimits);
        assert_eq!(fallback.wanted.harness, HarnessKind::Codex);
    }
}
