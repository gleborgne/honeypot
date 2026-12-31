//! The points the human sends to an agent.

use honeypot_core::AgentRef;
use serde::{Deserialize, Serialize};

/// Who gets the points, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointsRoute {
    pub to: Recipient,
    pub when: When,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    #[serde(flatten)]
    pub agent: AgentRef,
    /// What the human calls it.
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// In the middle of its turn, or at once when it waits for a message.
    Now,
    EndOfTurn,
}
