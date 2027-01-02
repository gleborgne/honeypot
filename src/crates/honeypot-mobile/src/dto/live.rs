//! What a phone is told on its live connection.

use serde::Serialize;
use ts_rs::TS;

/// Sent on the WebSocket `/api/events`: read the screen again.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum LiveMessage {
    /// What the phone did not name in its views changed: read it again. Increasing within one
    /// connection.
    Revision { revision: u32 },
    /// The same, for a phone that named nothing.
    Changed,
    /// A view the phone holds became another: `patch` (`api/patch.ts`) turns the version `base`
    /// into `tag`. The next one leaves once the phone said it has this one.
    View {
        path: String,
        base: String,
        tag: String,
        #[ts(type = "unknown")]
        patch: serde_json::Value,
    },
    /// A view changed by more than what is worth sending here: read it again.
    Stale { path: String },
    /// Every 25 seconds: without it for a minute, the connection is dead.
    Ping,
    /// This phone was revoked.
    Revoked,
}
