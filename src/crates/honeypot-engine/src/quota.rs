//! The accounts whose quota is exhausted, and a wake-up when something about them changes.

use std::collections::HashMap;
use std::sync::Mutex;

use honeypot_core::HarnessKind;
use jiff::Timestamp;
use tokio::sync::Notify;

use crate::scheduler::QuotaKey;
use crate::sync::lock;

#[derive(Default)]
pub(crate) struct QuotaBoard {
    /// Since when nothing is left of each.
    paused: Mutex<HashMap<QuotaKey, Timestamp>>,
    changed: Notify,
    /// Held while a run or a chat changes account: two of its agents may want to at once.
    pub switching: Mutex<()>,
}

impl QuotaBoard {
    pub fn pause(&self, account: QuotaKey) {
        lock(&self.paused).insert(account, Timestamp::now());
        self.changed();
    }

    pub fn restore(&self, account: &QuotaKey) {
        lock(&self.paused).remove(account);
        self.changed();
    }

    /// Every account of `harness` is worth another try. Returns those that were paused.
    pub fn restore_all(&self, harness: HarnessKind) -> Vec<QuotaKey> {
        let mut restored = Vec::new();
        lock(&self.paused).retain(|key, _| {
            let keep = key.harness != harness;
            if !keep {
                restored.push(key.clone());
            }
            keep
        });
        self.changed();
        restored
    }

    pub fn is_paused(&self, account: &QuotaKey) -> bool {
        lock(&self.paused).contains_key(account)
    }

    pub fn paused(&self) -> Vec<(QuotaKey, Timestamp)> {
        lock(&self.paused)
            .iter()
            .map(|(k, since)| (k.clone(), *since))
            .collect()
    }

    /// Those who wait look again: an account changed, or the one a run works under.
    pub fn changed(&self) {
        self.changed.notify_waiters();
    }

    /// Until `check` finds something. It is asked again after each change.
    pub async fn until<T>(&self, mut check: impl FnMut() -> Option<T>) -> T {
        loop {
            // Created before the check: `notify_waiters` reaches it even if not polled yet.
            let changed = self.changed.notified();
            if let Some(found) = check() {
                return found;
            }
            changed.await;
        }
    }
}
