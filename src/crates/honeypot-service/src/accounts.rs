//! The accounts of the harnesses, and what is left of each one (spec §14).
//!
//! The sign-in of the machine is an account of every harness. Claude Code and Codex may have
//! others: a name and a folder of the data folder, where the harness keeps everything about it.

mod levels;
mod manage;
mod refresh;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use honeypot_core::accounts::{AccountView, AccountsView, GaugeState, HarnessAccounts};
use honeypot_core::limits::DEFAULT_WARN_FROM;
use honeypot_core::roles::FallbackReason;
use honeypot_core::{HarnessKind, LimitReport};
use honeypot_engine::scheduler::QuotaKey;
use honeypot_engine::{AccountHost, AccountUse, HarnessRegistry};
use honeypot_harness::account::{HarnessAccount, carry};
use honeypot_store::{AccountBook, DataLayout, HarnessBook};
use jiff::Timestamp;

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
    /// Work stopped by an empty quota starts again by itself.
    resume_on_reset: AtomicBool,
    book: Mutex<AccountBook>,
    /// The sign-ins of the machine, for the harnesses that can hold several accounts.
    logins: Vec<Arc<HarnessAccount>>,
    /// The other accounts, once somebody asked for them.
    added: Mutex<HashMap<QuotaKey, Arc<HarnessAccount>>>,
    signed_in: Mutex<HashMap<QuotaKey, Option<bool>>>,
}

impl Accounts {
    pub fn open(
        layout: &DataLayout,
        harnesses: HarnessRegistry,
        logins: Vec<Arc<HarnessAccount>>,
    ) -> Self {
        Self {
            book: Mutex::new(AccountBook::open(layout)),
            logins,
            added: Mutex::default(),
            signed_in: Mutex::default(),
            harnesses,
            levels: Mutex::new(Levels::open(layout.root().join("limits.json"))),
            hidden: Mutex::default(),
            refreshing: AtomicBool::new(false),
            warn_from: AtomicU8::new(DEFAULT_WARN_FROM),
            resume_on_reset: AtomicBool::new(true),
        }
    }

    pub(crate) fn harnesses(&self) -> &HarnessRegistry {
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

    fn book(&self) -> MutexGuard<'_, AccountBook> {
        lock(&self.book)
    }

    fn machine_login(&self, harness: HarnessKind) -> Option<&Arc<HarnessAccount>> {
        self.logins.iter().find(|l| l.harness() == harness)
    }

    /// The folder of an added account that exists.
    fn folder(&self, key: &QuotaKey) -> Option<PathBuf> {
        let id = key.account.as_deref()?;
        let book = self.book();
        book.harness(key.harness).get(Some(id))?;
        Some(book.folder(key.harness, id))
    }

    /// What tells the harness to use `key`: nothing for the sign-in of the machine.
    fn env(&self, key: &QuotaKey) -> Vec<(String, String)> {
        self.machine_login(key.harness)
            .zip(self.folder(key))
            .map(|(login, folder)| login.folder_env(&folder))
            .into_iter()
            .collect()
    }

    /// How to sign in to an account. `None`: it does not exist, or HoneyPot cannot.
    pub fn login(&self, key: &QuotaKey) -> Option<Arc<HarnessAccount>> {
        let machine = self.machine_login(key.harness)?;
        if key.account.is_none() {
            return Some(Arc::clone(machine));
        }
        let folder = self.folder(key)?;
        let mut added = lock(&self.added);
        let login = added
            .entry(key.clone())
            .or_insert_with(|| Arc::new(machine.in_folder(&folder)));
        Some(Arc::clone(login))
    }

    /// The accounts of `harness`, in the order of the person.
    fn keys(&self, harness: HarnessKind) -> (HarnessBook, Vec<QuotaKey>) {
        // Without a sign-in to copy, what the file says cannot be used.
        let book = match self.machine_login(harness) {
            Some(_) => self.book().harness(harness),
            None => HarnessBook::default(),
        };
        let keys = book
            .accounts
            .iter()
            .map(|account| QuotaKey {
                harness,
                account: account.id.clone(),
            })
            .collect();
        (book, keys)
    }

    /// Every account HoneyPot can sign in to.
    pub fn with_login(&self) -> Vec<QuotaKey> {
        self.logins
            .iter()
            .flat_map(|login| self.keys(login.harness()).1)
            .collect()
    }

    /// What a harness said of its sign-in. Whether it is news.
    pub fn set_signed_in(&self, key: &QuotaKey, signed_in: Option<bool>) -> bool {
        lock(&self.signed_in).insert(key.clone(), signed_in) != Some(signed_in)
    }

    fn signed_in(&self, key: &QuotaKey) -> Option<bool> {
        lock(&self.signed_in).get(key).copied().flatten()
    }

    /// Nothing was left at `since`, and no window started again since then.
    fn still_empty(&self, key: &QuotaKey, since: Timestamp, now: Timestamp) -> bool {
        let levels = self.levels();
        let renewed = levels.get(&key.to_string()).is_some_and(|level| {
            level.limits.windows.iter().any(|w| {
                w.window
                    .resets_at
                    .is_some_and(|reset| since < reset && reset <= now)
            })
        });
        !renewed
    }

    /// Whether work may go on under `key`, as far as anybody knows.
    fn has_credit(&self, key: &QuotaKey, paused: &[(QuotaKey, Timestamp)], now: Timestamp) -> bool {
        let empty = paused
            .iter()
            .any(|(k, since)| k == key && self.still_empty(key, *since, now));
        if empty || self.signed_in(key) == Some(false) {
            return false;
        }
        let levels = self.levels();
        let reached = levels.get(&key.to_string()).is_some_and(|level| {
            let mut whole = level
                .limits
                .windows
                .iter()
                .filter(|w| w.window.scope.is_none());
            whole.any(|w| w.is_reached(now))
        });
        !reached
    }

    /// Why no work can start on `harness` now. What nobody knows is no reason.
    fn unusable(
        &self,
        harness: HarnessKind,
        paused: &[(QuotaKey, Timestamp)],
        now: Timestamp,
    ) -> Option<FallbackReason> {
        if !self.harnesses.kinds().contains(&harness) {
            return Some(FallbackReason::NoAccount);
        }
        let (book, keys) = self.keys(harness);
        let used = |key: &&QuotaKey| book.auto_switch || key.account == book.default;
        let used: Vec<&QuotaKey> = keys.iter().filter(used).collect();
        if used.iter().all(|key| self.signed_in(key) == Some(false)) {
            return Some(FallbackReason::NoAccount);
        }
        let empty = !used.iter().any(|key| self.has_credit(key, paused, now));
        empty.then_some(FallbackReason::NoQuota)
    }

    pub fn set_resume_on_reset(&self, on: bool) {
        self.resume_on_reset.store(on, Ordering::Relaxed);
    }

    pub fn resume_on_reset(&self) -> bool {
        self.resume_on_reset.load(Ordering::Relaxed)
    }

    pub fn set_warn_from(&self, share: u8) {
        self.warn_from.store(share, Ordering::Relaxed);
    }
}

impl Core {
    /// Why no work can start on `harness` now, `None` when it can.
    pub(crate) fn unusable(&self, harness: HarnessKind) -> Option<FallbackReason> {
        let paused = self.engine.exhausted_accounts();
        self.accounts.unusable(harness, &paused, self.now())
    }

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
        let (book, keys) = self.accounts.keys(harness);
        let machine = harness.to_string();
        let unknown = {
            let levels = self.accounts.levels();
            levels
                .get(&machine)
                .is_none_or(|l| l.gauge == GaugeState::Unread)
        };
        let hidden = lock(&self.accounts.hidden).contains(&machine);
        if keys.len() == 1 && (hidden || unknown) {
            return None;
        }
        let paused = self.engine.exhausted_accounts();
        let login = self.accounts.machine_login(harness);
        Some(HarnessAccounts {
            harness,
            accounts: keys
                .iter()
                .zip(&book.accounts)
                .map(|(key, account)| AccountView {
                    name: account.name.clone(),
                    is_default: book.default == account.id,
                    ..self.account_view(key, &paused)
                })
                .collect(),
            several: login.is_some(),
            auto_switch: book.auto_switch,
            external: login.and_then(|l| l.external()).map(str::to_owned),
        })
    }

    fn account_view(&self, key: &QuotaKey, paused: &[(QuotaKey, Timestamp)]) -> AccountView {
        let quota = key.to_string();
        let level = self.accounts.levels().get(&quota).cloned();
        let level = level.unwrap_or_default();
        let now = self.now();
        AccountView {
            name: None,
            is_default: false,
            signed_in: match self.engine.signed_out(key.clone()) {
                Some(_) => Some(false),
                None => self.accounts.signed_in(key),
            },
            gauge: level.gauge,
            limits: level.limits,
            seen: level.seen,
            paused: paused
                .iter()
                .any(|(k, since)| k == key && self.accounts.still_empty(key, *since, now)),
            quota,
        }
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
        if account.account.is_some() && core.accounts.folder(account).is_none() {
            return;
        }
        let quota = account.to_string();
        core.accounts.show(&quota);
        if core.accounts.levels().take(&quota, report, now) {
            core.publish(Frame::AccountsChanged);
        }
    }

    fn default_account(&self, harness: HarnessKind) -> QuotaKey {
        let account = self
            .core
            .upgrade()
            .and_then(|core| core.accounts.keys(harness).0.default);
        QuotaKey { harness, account }
    }

    fn account(&self, key: &QuotaKey) -> Option<AccountUse> {
        let Some(id) = &key.account else {
            return Some(AccountUse::default());
        };
        let core = self.core.upgrade()?;
        let accounts = &core.accounts;
        accounts.machine_login(key.harness)?;
        let known = accounts.book().harness(key.harness);
        Some(AccountUse {
            name: known.get(Some(id))?.name.clone(),
            env: accounts.env(key).into_iter().collect(),
        })
    }

    /// The next one in the order of the person, from `from` on and round again. An account an
    /// agent found empty counts again only when one of its windows started again since: two
    /// empty accounts never send the work back and forth.
    fn next_account(&self, from: &QuotaKey, paused: &[(QuotaKey, Timestamp)]) -> Option<QuotaKey> {
        let core = self.core.upgrade()?;
        let (book, keys) = core.accounts.keys(from.harness);
        if !book.auto_switch {
            return None;
        }
        let now = core.now();
        let at = keys.iter().position(|k| k == from).map_or(0, |at| at + 1);
        keys.iter()
            .cycle()
            .skip(at)
            .take(keys.len())
            .find(|key| *key != from && core.accounts.has_credit(key, paused, now))
            .cloned()
    }

    fn carry(&self, session: &str, from: &QuotaKey, to: &QuotaKey) -> std::io::Result<bool> {
        let folder = |key| self.core.upgrade()?.accounts.login(key)?.folder();
        match (folder(from), folder(to)) {
            (Some(old), Some(new)) => carry(from.harness, session, &old, &new),
            _ => Ok(false),
        }
    }
}
