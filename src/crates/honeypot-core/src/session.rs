//! The settings of a live agent session, and what its context holds.

use serde::{Deserialize, Serialize};

/// How much an agent may do without asking. Applied on top of the rules of the root folder:
/// what these rules deny stays denied in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    /// Everything that is not plain reading asks first.
    AskAll,
    /// Edits in the workspace need no answer; the rest follows the rules.
    EditFreely,
    /// The rules of the root folder, as they are.
    #[default]
    FollowRules,
    /// Nothing asks any more.
    Full,
}

impl AccessMode {
    pub const ALL: [Self; 4] = [
        Self::AskAll,
        Self::EditFreely,
        Self::FollowRules,
        Self::Full,
    ];

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What the human chose for one agent, over its definition.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionSettings {
    #[serde(default, skip_serializing_if = "AccessMode::is_default")]
    pub mode: AccessMode,
    /// Absent: the model of the agent definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Absent: the effort of the agent definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl SessionSettings {
    /// These settings with `change` applied.
    pub fn with(&self, change: &SettingsChange) -> Self {
        Self {
            mode: change.mode.unwrap_or(self.mode),
            model: change.model.clone().or_else(|| self.model.clone()),
            effort: change.effort.clone().or_else(|| self.effort.clone()),
        }
    }
}

/// A change of [`SessionSettings`]: an absent field stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SettingsChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<AccessMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What the human can do with a session of a harness, besides writing to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionControls {
    /// Stop the running turn and keep the conversation.
    pub stop_turn: bool,
    /// Change the access mode: the harness asks HoneyPot before it acts.
    pub access_mode: bool,
    /// Change the model, at once or by resuming the session between two turns.
    pub model: bool,
    /// Change the effort, in the same way.
    pub effort: bool,
    /// The harness tells what its context holds.
    pub context_use: bool,
}

impl SessionControls {
    pub const ALL: Self = Self {
        stop_turn: true,
        access_mode: true,
        model: true,
        effort: true,
        context_use: true,
    };
}

/// What the context of an agent holds, as its harness reported it. Absent: not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContextUse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// Size of the context window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

impl ContextUse {
    /// This use, completed by a newer report: what the report does not say stays.
    pub fn updated(self, newer: Self) -> Self {
        Self {
            tokens: newer.tokens.or(self.tokens),
            window: newer.window.or(self.window),
        }
    }
}
