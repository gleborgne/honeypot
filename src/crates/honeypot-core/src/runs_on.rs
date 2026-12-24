//! What an agent runs on, when the agent that creates it does not take its profile as it is.

use serde::{Deserialize, Serialize};

use crate::HarnessKind;

/// The harness, model and effort asked for a new agent. What is absent comes from its profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunsOn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl RunsOn {
    /// The profile is taken as it is.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Without the names left blank.
    pub fn trimmed(self) -> Self {
        let name =
            |text: Option<String>| text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        Self {
            harness: self.harness,
            model: name(self.model),
            effort: name(self.effort),
        }
    }
}
