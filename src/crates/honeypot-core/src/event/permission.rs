//! The answer to a permission request, and where "always" is remembered.

use serde::{Deserialize, Serialize};

/// Answer to a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    AllowOnce,
    /// Allow, and remember the rule for every agent of the project
    /// (`learned_permissions` of `project.yaml`, spec §5).
    AllowAlwaysProject,
    /// Allow, and remember the rule for this agent (`learned_permissions` of its YAML).
    AllowAlwaysAgent,
    Deny,
}

/// Where an "allow always" answer is remembered (spec §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnScope {
    /// `learned_permissions` of the project's `project.yaml`: every agent of the project.
    Project,
    /// `learned_permissions` of the agent's definition.
    Agent,
}

impl PermissionDecision {
    /// The request goes through (once or always).
    pub fn is_allow(self) -> bool {
        !matches!(self, Self::Deny)
    }

    /// Where the rule is remembered, for an "allow always" answer.
    pub fn learn_scope(self) -> Option<LearnScope> {
        match self {
            Self::AllowAlwaysProject => Some(LearnScope::Project),
            Self::AllowAlwaysAgent => Some(LearnScope::Agent),
            Self::AllowOnce | Self::Deny => None,
        }
    }
}
