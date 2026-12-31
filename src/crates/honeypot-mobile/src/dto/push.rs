//! The notifications of a phone.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/push`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PushState {
    /// This phone asked to be told when something waits.
    pub on: bool,
}

/// `POST /api/push/key`: what the browser subscribes with, made for this phone alone.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PushKey {
    pub key: String,
}

/// `POST /api/push/on`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PushBody {
    /// Where the maker of the browser takes the notifications of this phone.
    pub endpoint: String,
}
