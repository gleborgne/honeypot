//! The commands a harness offers in a conversation (`/review`, `/compact`…).

use serde::{Deserialize, Serialize};

/// A command the human can write at the start of a message, after a `/`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SlashCommand {
    /// Without the `/`.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// What to write after the name, as the harness says it (`<branch>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}
