//! The accounts of the demo and what is left of them. Claude Code is out of credit as long as
//! its quota is paused: the demo task that waits for it says the same.

use honeypot_core::HarnessKind;
use honeypot_core::accounts::{AccountView, AccountsView, GaugeState, HarnessAccounts};
use honeypot_core::limits::{AccountLimits, LimitReading, LimitWindow};

use super::{MockClient, State, mock_ago};
use crate::ClientResult;
use crate::accounts::AccountsClient;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// What the human did with the accounts of the demo.
#[derive(Default)]
pub(super) struct Demo {
    /// The closed warnings.
    seen: Vec<(String, String)>,
}

/// `(id, minutes, scope, used, seconds before the reset)`.
type Window = (
    &'static str,
    Option<u32>,
    Option<&'static str>,
    Option<u8>,
    i64,
);

fn windows(windows: &[Window], read_ago: i64) -> AccountLimits {
    let windows = windows.iter().map(|&(id, minutes, scope, used, reset)| {
        let window = LimitWindow {
            id: id.into(),
            minutes,
            scope: scope.map(str::to_owned),
            used,
            resets_at: Some(mock_ago(-reset)),
        };
        LimitReading {
            window,
            read_at: mock_ago(read_ago),
        }
    });
    AccountLimits {
        windows: windows.collect(),
    }
}

impl State {
    pub(super) fn accounts_view(&self) -> AccountsView {
        let account = |quota: &str, limits: AccountLimits, paused: bool| AccountView {
            quota: quota.into(),
            name: None,
            is_default: true,
            gauge: GaugeState::Read,
            limits,
            seen: (self.accounts.seen.iter())
                .filter(|(of, _)| of == quota)
                .map(|(_, period)| period.clone())
                .collect(),
            paused,
        };
        let used = if self.claude_paused { 100 } else { 73 };
        let claude = windows(
            &[
                ("five_hour", Some(300), None, Some(used), 70 * 60),
                ("seven_day", Some(10_080), None, Some(41), 4 * DAY),
                (
                    "seven_day_opus",
                    Some(10_080),
                    Some("Opus"),
                    Some(58),
                    4 * DAY,
                ),
            ],
            40,
        );
        let codex = windows(
            &[
                ("primary", Some(300), None, Some(11), 3 * HOUR),
                ("secondary", Some(10_080), None, Some(6), 6 * DAY),
            ],
            // An old reading.
            2 * HOUR,
        );
        let antigravity = windows(
            &[
                ("gemini", Some(10_080), Some("Gemini"), Some(46), 2 * DAY),
                ("claude", Some(10_080), Some("Claude"), None, 2 * DAY),
            ],
            90,
        );
        let harness = |harness, account| HarnessAccounts {
            harness,
            accounts: vec![account],
        };
        AccountsView {
            harnesses: vec![
                harness(
                    HarnessKind::Claude,
                    account("claude", claude, self.claude_paused),
                ),
                harness(HarnessKind::Codex, account("codex", codex, false)),
                harness(
                    HarnessKind::Antigravity,
                    account("antigravity", antigravity, false),
                ),
            ],
            warn_from: crate::settings::mock_settings().settings.limits_warn_from,
            ..AccountsView::default()
        }
    }
}

impl AccountsClient for MockClient {
    fn accounts(&self) -> ClientResult<AccountsView> {
        Ok(self.lock().accounts_view())
    }

    fn refresh_accounts(&self) -> ClientResult<AccountsView> {
        self.accounts()
    }

    fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> ClientResult<AccountsView> {
        let mut s = self.lock();
        let closed = periods.iter().map(|p| (quota.to_owned(), p.clone()));
        s.accounts.seen.extend(closed);
        s.changed();
        Ok(s.accounts_view())
    }
}
