//! How often an agent says where it is in its work, counted from its events: a rule nobody
//! measures is a rule nobody follows.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::pulse::bare;

/// Whether a call of this tool says where the agent is. The to-do list of a harness is not a
/// tool of ours: it comes as `AgentProgress`.
pub fn tells_progress(tool: &str) -> bool {
    matches!(
        bare(tool),
        "report_progress" | "update_item" | "update_items"
    )
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracking {
    /// Its tool calls, without those that say where it is.
    #[serde(default)]
    pub actions: u32,
    /// How many times it said where it is. Several calls in a row, without work in between,
    /// are one time: ten items closed at the end tell the human nothing on the way.
    #[serde(default)]
    pub signs: u32,
    /// How many times HoneyPot had to ask.
    #[serde(default)]
    pub reminders: u32,
    /// Its tool calls since the last sign.
    #[serde(default)]
    pub quiet_actions: u32,
    /// Its last sign, or its first action when it gave none.
    #[serde(default)]
    pub quiet_since: Option<Timestamp>,
}

impl Tracking {
    /// It called a tool that says nothing of its progress.
    pub(super) fn acted(&mut self, ts: Timestamp) {
        self.actions += 1;
        self.quiet_actions += 1;
        self.quiet_since.get_or_insert(ts);
    }

    pub(super) fn told(&mut self, ts: Timestamp) {
        if self.signs == 0 || self.quiet_actions > 0 {
            self.signs += 1;
        }
        self.quiet_actions = 0;
        self.quiet_since = Some(ts);
    }

    pub(super) fn reminded(&mut self) {
        self.reminders += 1;
    }
}
