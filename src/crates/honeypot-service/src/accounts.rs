//! The accounts of the harnesses, and what is left of each one (spec §14).

mod levels;
mod refresh;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use honeypot_core::accounts::{AccountView, AccountsView, GaugeState, HarnessAccounts};
use honeypot_core::limits::DEFAULT_WARN_FROM;
use honeypot_core::{HarnessKind, LimitReport};
use honeypot_engine::scheduler::QuotaKey;
use honeypot_engine::{AccountHost, HarnessRegistry};
use honeypot_store::DataLayout;

use crate::core::{Core, Frame, lock};
use levels::Levels;
pub use refresh::keep_fresh;

/// The accounts and their levels.
pub struct Accounts {
    harnesses: HarnessRegistry,
    levels: Mutex<Levels>,
    /// The quotas of the harnesses this machine does not have.
    hidden: Mutex<BTreeSet<String>>,
    refreshing: AtomicBool,
    warn_from: AtomicU8,
}

impl Accounts {
    pub fn open(layout: &DataLayout, harnesses: HarnessRegistry) -> Self {
        Self {
            harnesses,
            levels: Mutex::new(Levels::open(layout.root().join("limits.json"))),
            hidden: Mutex::default(),
            refreshing: AtomicBool::new(false),
            warn_from: AtomicU8::new(DEFAULT_WARN_FROM),
        }
    }

    fn harnesses(&self) -> &HarnessRegistry {
        &self.harnesses
    }

    fn levels(&self) -> MutexGuard<'_, Levels> {
        lock(&self.levels)
    }

    fn start_refresh(&self) -> bool {
        !self.refreshing.swap(true, Ordering::AcqRel)
    }

    fn end_refresh(&self) {
        self.refreshing.store(false, Ordering::Release);
    }

    fn hide(&self, quota: &str) -> bool {
        lock(&self.hidden).insert(quota.to_owned())
    }

    fn show(&self, quota: &str) {
        lock(&self.hidden).remove(quota);
    }

    pub fn set_warn_from(&self, share: u8) {
        self.warn_from.store(share, Ordering::Relaxed);
    }
}

impl Core {
    pub fn accounts_view(&self) -> AccountsView {
        let harnesses = self
            .accounts
            .harnesses
            .kinds()
            .into_iter()
            .filter_map(|harness| self.harness_accounts(harness))
            .collect();
        AccountsView {
            warn_from: self.accounts.warn_from.load(Ordering::Relaxed),
            refreshing: self.accounts.refreshing.load(Ordering::Acquire),
            harnesses,
        }
    }

    /// `None`: this machine does not have the harness, or it is not known yet.
    fn harness_accounts(&self, harness: HarnessKind) -> Option<HarnessAccounts> {
        let key = QuotaKey::harness(harness);
        let quota = key.to_string();
        let level = self.accounts.levels().get(&quota).cloned();
        let hidden = lock(&self.accounts.hidden).contains(&quota);
        let level = level.filter(|l| !hidden && l.gauge != GaugeState::Unread)?;
        Some(HarnessAccounts {
            harness,
            accounts: vec![AccountView {
                name: None,
                is_default: true,
                gauge: level.gauge,
                limits: level.limits,
                seen: level.seen,
                paused: self.engine.scheduler().inspect(|s| s.is_paused(&key)),
                quota,
            }],
        })
    }

    /// The person closed a warning. `false`: nothing to close.
    pub fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> bool {
        let changed = self.accounts.levels().close_warnings(quota, periods);
        if changed {
            self.publish(Frame::AccountsChanged);
        }
        changed
    }
}

struct Host {
    core: Weak<Core>,
}

/// Injects the host into the engine (at startup).
pub fn install(core: &Arc<Core>) {
    core.engine.set_account_host(Arc::new(Host {
        core: Arc::downgrade(core),
    }));
}

impl AccountHost for Host {
    fn limits_read(&self, account: &QuotaKey, report: LimitReport) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let now = core.now();
        let quota = account.to_string();
        core.accounts.show(&quota);
        if core.accounts.levels().take(&quota, report, now) {
            core.publish(Frame::AccountsChanged);
        }
    }
}
