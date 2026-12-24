//! The accounts the agents work under, kept by the service: the engine says what it learns of
//! them.

use std::sync::{Arc, PoisonError};

use honeypot_core::LimitReport;

use crate::execution::Engine;
use crate::execution::ctx::Services;
use crate::scheduler::QuotaKey;

/// What keeps the accounts, injected by the service.
pub trait AccountHost: Send + Sync {
    /// A harness said what is left of the subscription of an account.
    fn limits_read(&self, account: &QuotaKey, report: LimitReport);
}

impl Services {
    pub fn account_host(&self) -> Option<Arc<dyn AccountHost>> {
        self.accounts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn limits_read(&self, account: &QuotaKey, report: LimitReport) {
        if let Some(host) = self.account_host() {
            host.limits_read(account, report);
        }
    }
}

impl Engine {
    /// Injects what keeps the accounts. Without it, every agent works under the sign-in of the
    /// machine.
    pub fn set_account_host(&self, host: Arc<dyn AccountHost>) {
        *self
            .services
            .accounts
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(host);
    }
}
