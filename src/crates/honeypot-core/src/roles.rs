//! A model for each role of a team (spec §4 "A model per role"): the choices of the human for
//! this machine. A role changes what an agent runs on, never what it may do.

use serde::{Deserialize, Serialize};

use crate::{HarnessKind, RunsOn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    /// The supervisor of a team.
    Chief,
    Developer,
    Reviewer,
    /// The short jobs of the concierge.
    SmallJobs,
}

impl TeamRole {
    pub const ALL: [Self; 4] = [
        Self::Chief,
        Self::Developer,
        Self::Reviewer,
        Self::SmallJobs,
    ];
}

/// One lowercase word: the levels belong to each harness and each model.
pub fn is_effort_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// What a role runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleModel {
    pub harness: HarnessKind,
    /// `None`: the default model of the harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl RoleModel {
    pub fn runs_on(&self) -> RunsOn {
        RunsOn {
            harness: Some(self.harness),
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
        .trimmed()
    }

    /// Its names can be given to a program, and its harness can do the work of the role.
    pub fn suits(&self, role: TeamRole) -> bool {
        let model = self.model.as_deref().is_none_or(|t| {
            !t.is_empty()
                && !t.starts_with('-')
                && !t.chars().any(|c| c.is_control() || c.is_whitespace())
        });
        let effort = self.effort.as_deref().is_none_or(is_effort_name);
        let works = match role {
            TeamRole::SmallJobs => self.harness.runs_concierge(),
            // It needs a command, which only an agent file gives.
            _ => self.harness != HarnessKind::Acp,
        };
        works && model && effort
    }
}

/// The choices of a machine. An empty one: "like the agent", its file decides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleModels {
    pub chief: Option<RoleModel>,
    pub developer: Option<RoleModel>,
    pub reviewer: Option<RoleModel>,
    pub small_jobs: Option<RoleModel>,
}

impl RoleModels {
    pub fn get(&self, role: TeamRole) -> Option<&RoleModel> {
        match role {
            TeamRole::Chief => self.chief.as_ref(),
            TeamRole::Developer => self.developer.as_ref(),
            TeamRole::Reviewer => self.reviewer.as_ref(),
            TeamRole::SmallJobs => self.small_jobs.as_ref(),
        }
    }

    pub fn set(&mut self, role: TeamRole, choice: Option<RoleModel>) {
        *match role {
            TeamRole::Chief => &mut self.chief,
            TeamRole::Developer => &mut self.developer,
            TeamRole::Reviewer => &mut self.reviewer,
            TeamRole::SmallJobs => &mut self.small_jobs,
        } = choice;
    }
}

/// Why the choice of the human was left aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackReason {
    /// No account of this harness is signed in.
    NoAccount,
    /// Its account has nothing left for now.
    NoQuota,
    /// The tools of the agent are limited, with names that mean nothing to another harness.
    ToolLimits,
}

/// A role does not run on what the human chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleFallback {
    pub role: TeamRole,
    pub wanted: RoleModel,
    pub reason: FallbackReason,
}

impl RoleFallback {
    /// The text of the catalogs. Takes `harness`.
    pub fn key(&self) -> &'static str {
        match self.reason {
            FallbackReason::NoAccount => "roles.fallback.no_account",
            FallbackReason::NoQuota => "roles.fallback.no_quota",
            FallbackReason::ToolLimits => "roles.fallback.tool_limits",
        }
    }
}

/// The model HoneyPot recommends for a role, `None` when it knows nothing of the harness.
pub fn recommended(role: TeamRole, harness: HarnessKind) -> Option<&'static str> {
    (harness == HarnessKind::Claude).then_some(match role {
        TeamRole::Chief | TeamRole::Reviewer => "opus",
        TeamRole::Developer => "sonnet",
        TeamRole::SmallJobs => "haiku",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_role_has_its_own_choice() {
        let mut roles = RoleModels::default();
        for (n, role) in TeamRole::ALL.into_iter().enumerate() {
            assert_eq!(roles.get(role), None);
            let choice = RoleModel {
                harness: HarnessKind::Claude,
                model: Some(n.to_string()),
                effort: None,
            };
            roles.set(role, Some(choice.clone()));
            assert_eq!(roles.get(role), Some(&choice));
        }
        let choice = |harness, model: &str| RoleModel {
            harness,
            model: Some(model.to_owned()),
            effort: None,
        };
        assert!(choice(HarnessKind::Claude, "opus").suits(TeamRole::Reviewer));
        assert!(!choice(HarnessKind::Claude, "--yolo").suits(TeamRole::Reviewer));
        assert!(!choice(HarnessKind::Acp, "x").suits(TeamRole::Reviewer));
        assert!(!choice(HarnessKind::Antigravity, "x").suits(TeamRole::SmallJobs));
        let effort = |effort: &str| RoleModel {
            effort: Some(effort.to_owned()),
            ..choice(HarnessKind::Claude, "opus")
        };
        assert!(effort("xhigh").suits(TeamRole::Reviewer));
        assert!(!effort("High").suits(TeamRole::Reviewer));
        let read: RoleModels = serde_json::from_str("{}").unwrap();
        assert_eq!(read, RoleModels::default());
    }
}
