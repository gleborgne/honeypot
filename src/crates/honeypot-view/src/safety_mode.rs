//! The safety mode of an agent: one choice that fills the five permission rules (spec §5).
//!
//! A mode is not stored: the YAML file only holds the rules, and the mode is read back from them.
//! Rules that match no mode are a custom setting.

use honeypot_config::model::{PermissionMode, PermissionPolicy, PermissionRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyMode {
    /// Every change and every command waits for the human.
    AskFirst,
    /// Free edits in the workspace; commands, network and deletions ask.
    AcceptEdits,
    /// Works alone, and only asks before deleting.
    Autonomous,
    /// Never asks.
    FullAccess,
}

/// From the most careful to the most open.
pub const SAFETY_MODES: [SafetyMode; 4] = [
    SafetyMode::AskFirst,
    SafetyMode::AcceptEdits,
    SafetyMode::Autonomous,
    SafetyMode::FullAccess,
];

impl SafetyMode {
    /// The five rules of the mode.
    pub fn policy(self) -> PermissionPolicy {
        use PermissionMode::{Allow, Ask, Deny, Workspace};
        let (edit, run, network, delete, push) = match self {
            Self::AskFirst => (Ask, Ask, Ask, Ask, Deny),
            Self::AcceptEdits => (Workspace, Ask, Ask, Ask, Deny),
            Self::Autonomous => (Workspace, Allow, Allow, Ask, Deny),
            Self::FullAccess => (Allow, Allow, Allow, Allow, Allow),
        };
        let rule = |mode| Some(PermissionRule::Mode(mode));
        PermissionPolicy {
            edit_files: rule(edit),
            run_commands: rule(run),
            network: rule(network),
            delete_files: rule(delete),
            git_push: rule(push),
        }
    }

    /// The mode `policy` amounts to, `None` for a custom setting. A rule that is not set counts
    /// as HoneyPot's default, and a push that asks counts as a push that is refused.
    pub fn of(policy: &PermissionPolicy) -> Option<Self> {
        let mut full = Self::AcceptEdits.policy().overlay(policy);
        if full.git_push == Some(PermissionRule::Mode(PermissionMode::Ask)) {
            full.git_push = Some(PermissionRule::Mode(PermissionMode::Deny));
        }
        SAFETY_MODES.into_iter().find(|mode| mode.policy() == full)
    }

    pub fn title_key(self) -> &'static str {
        match self {
            Self::AskFirst => "ui.catalog.safety.ask_first",
            Self::AcceptEdits => "ui.catalog.safety.accept_edits",
            Self::Autonomous => "ui.catalog.safety.autonomous",
            Self::FullAccess => "ui.catalog.safety.full_access",
        }
    }

    pub fn hint_key(self) -> &'static str {
        match self {
            Self::AskFirst => "ui.catalog.safety.ask_first_hint",
            Self::AcceptEdits => "ui.catalog.safety.accept_edits_hint",
            Self::Autonomous => "ui.catalog.safety.autonomous_hint",
            Self::FullAccess => "ui.catalog.safety.full_access_hint",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_reads_back_from_its_rules() {
        for mode in SAFETY_MODES {
            assert_eq!(SafetyMode::of(&mode.policy()), Some(mode));
        }
    }

    #[test]
    fn rules_left_out_count_as_the_default() {
        let empty = PermissionPolicy::default();
        assert_eq!(SafetyMode::of(&empty), Some(SafetyMode::AcceptEdits));
        let push_asks = PermissionPolicy {
            git_push: Some(PermissionRule::Mode(PermissionMode::Ask)),
            ..SafetyMode::Autonomous.policy()
        };
        assert_eq!(SafetyMode::of(&push_asks), Some(SafetyMode::Autonomous));
    }

    #[test]
    fn other_rules_are_a_custom_setting() {
        let patterns = PermissionPolicy {
            run_commands: Some(PermissionRule::Patterns(vec!["cargo *".into()])),
            ..PermissionPolicy::default()
        };
        assert_eq!(SafetyMode::of(&patterns), None);
        let push_refused = PermissionPolicy {
            git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
            ..SafetyMode::FullAccess.policy()
        };
        assert_eq!(SafetyMode::of(&push_refused), None);
    }
}
