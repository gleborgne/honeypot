//! The accounts of the harnesses and what is left of each one (spec §14, "Subscription gauge").
//!
//! What the service answers and what the app shows are the same types. An account is named by
//! its quota: `claude` for the sign-in of the machine, `claude/work` for one HoneyPot added.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::HarnessKind;
use crate::limits::{AccountLimits, DEFAULT_WARN_FROM, LimitReading};

/// An account HoneyPot added, as a journal names it. The sign-in of the machine has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRef {
    /// Never changes: `work` in `claude/work`.
    pub id: String,
    /// What the person called it then.
    pub name: String,
}

/// Every harness that has an account on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountsView {
    /// Share used from which a window is worth a warning, in percent.
    pub warn_from: u8,
    /// The levels are being asked again.
    #[serde(default)]
    pub refreshing: bool,
    pub harnesses: Vec<HarnessAccounts>,
}

impl Default for AccountsView {
    fn default() -> Self {
        Self {
            warn_from: DEFAULT_WARN_FROM,
            refreshing: false,
            harnesses: Vec::new(),
        }
    }
}

impl AccountsView {
    pub fn account(&self, quota: &str) -> Option<(&HarnessAccounts, &AccountView)> {
        self.harnesses.iter().find_map(|h| {
            let account = h.accounts.iter().find(|a| a.quota == quota)?;
            Some((h, account))
        })
    }
}

/// The accounts of one harness, the sign-in of the machine first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessAccounts {
    pub harness: HarnessKind,
    pub accounts: Vec<AccountView>,
    /// HoneyPot can add accounts to it.
    #[serde(default)]
    pub several: bool,
    /// An agent whose account has nothing left goes on under the next one by itself.
    #[serde(default)]
    pub auto_switch: bool,
    /// What authenticates the harness instead of its accounts (`api_key`, `gateway`…): it
    /// counts for all of them.
    #[serde(default)]
    pub external: Option<String>,
}

impl HarnessAccounts {
    /// The account new agents work under.
    pub fn default_account(&self) -> Option<&AccountView> {
        self.accounts
            .iter()
            .find(|a| a.is_default)
            .or_else(|| self.accounts.first())
    }
}

/// What the harness said when it was last asked for its limits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaugeState {
    /// Not asked yet.
    #[default]
    Unread,
    Read,
    /// This harness, or this kind of sign-in, does not say its limits.
    Unsupported,
    /// It did not answer; what was read before stays.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    /// `claude`, `claude/work`.
    pub quota: String,
    /// `None`: the sign-in of the machine.
    #[serde(default)]
    pub name: Option<String>,
    pub is_default: bool,
    /// `None`: nobody knows, or no sign-in is needed.
    #[serde(default)]
    pub signed_in: Option<bool>,
    #[serde(default)]
    pub gauge: GaugeState,
    #[serde(flatten)]
    pub limits: AccountLimits,
    /// The windows whose warning was closed ([`LimitReading::period`]).
    #[serde(default)]
    pub seen: Vec<String>,
    /// Agents found the account without credit, and wait for it.
    #[serde(default)]
    pub paused: bool,
}

impl AccountView {
    /// The windows worth a warning the person has not closed, the tightest first.
    pub fn warnings(&self, warn_from: u8, now: Timestamp) -> Vec<&LimitReading> {
        let mut found = self.limits.from_share(warn_from, now);
        found.retain(|w| !self.seen.contains(&w.period()));
        found
    }

    /// Nothing is left: an agent was refused, or a limit of the whole account is reached. A
    /// limit of one model leaves the others.
    pub fn is_empty(&self, now: Timestamp) -> bool {
        self.paused
            || self
                .limits
                .windows
                .iter()
                .any(|w| w.window.scope.is_none() && w.is_reached(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{LimitReport, LimitWindow};

    fn account(used: u8, scope: Option<&str>) -> AccountView {
        let now = Timestamp::UNIX_EPOCH;
        let mut limits = AccountLimits::default();
        limits.take(
            LimitReport {
                windows: vec![LimitWindow {
                    id: "week".into(),
                    minutes: None,
                    scope: scope.map(str::to_owned),
                    used: Some(used),
                    resets_at: None,
                }],
                whole: true,
            },
            now,
        );
        AccountView {
            quota: "claude".into(),
            name: None,
            is_default: true,
            signed_in: None,
            gauge: GaugeState::Read,
            limits,
            seen: Vec::new(),
            paused: false,
        }
    }

    #[test]
    fn a_closed_warning_does_not_come_back() {
        let now = Timestamp::UNIX_EPOCH;
        let mut account = account(85, None);
        assert_eq!(account.warnings(80, now).len(), 1);
        assert_eq!(account.warnings(90, now).len(), 0);
        account.seen = vec!["week".into()];
        assert_eq!(account.warnings(80, now).len(), 0);
    }

    #[test]
    fn the_limit_of_one_model_does_not_empty_the_account() {
        let now = Timestamp::UNIX_EPOCH;
        assert!(account(100, None).is_empty(now));
        assert!(!account(100, Some("Opus")).is_empty(now));
        assert!(!account(99, None).is_empty(now));
    }

    #[test]
    fn the_view_reads_what_it_wrote() {
        let view = AccountsView {
            harnesses: vec![HarnessAccounts {
                harness: HarnessKind::Claude,
                accounts: vec![account(12, None)],
                several: true,
                auto_switch: false,
                external: None,
            }],
            ..AccountsView::default()
        };
        let text = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<AccountsView>(&text).unwrap(), view);
    }
}
