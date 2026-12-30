//! The subscriptions: every account of the harnesses, and what is used of each one.

use serde::Serialize;
use ts_rs::TS;

/// How full a limit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LimitLevel {
    Unknown,
    Calm,
    /// From the share the person chose on the PC.
    High,
    /// Nothing is left.
    Full,
}

/// One limit of an account.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AccountLimitView {
    /// "5 hours", "1 week".
    pub name: String,
    /// Share used, in percent, for the bar. `None`: nobody knows, and there is no bar.
    pub used: Option<u8>,
    /// "42% used", as on the PC.
    pub share: String,
    pub level: LimitLevel,
    /// "resets today 14:30 · read 2 h ago".
    pub when: String,
}

/// One row of `GET /api/accounts`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AccountRow {
    /// Names it among the others: `claude/work`.
    pub id: String,
    /// "Claude · Work".
    pub name: String,
    pub limits: Vec<AccountLimitView>,
    /// Why there is nothing, or nothing new, to show: "This account gives no limit."
    pub note: Option<String>,
}
