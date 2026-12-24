//! The account the agents of the run work under: one per harness, for the whole run.

use honeypot_core::HarnessKind;
use honeypot_core::event::SwitchCause;
use honeypot_core::projection::AccountInUse;

use crate::accounts::{Working, key_of};
use crate::error::EngineError;
use crate::scheduler::QuotaKey;
use crate::sync::lock;

use super::ExecutionCtx;

impl ExecutionCtx {
    /// The account the next session of `harness` starts under.
    pub fn account(&self, harness: HarnessKind) -> Working {
        let pinned = self
            .journal
            .with_state(|s| s.accounts.get(harness).cloned());
        self.services.working(harness, pinned.as_ref())
    }

    /// The agents of a harness leave `from` for `to`. `false`: they are there already.
    pub fn switch_account(
        &self,
        from: &QuotaKey,
        to: &QuotaKey,
        cause: SwitchCause,
    ) -> Result<bool, EngineError> {
        {
            let _switching = lock(&self.services.quota.switching);
            let now = self.account(from.harness);
            if now.key == *to {
                return Ok(false);
            }
            if now.key != *from {
                // Another agent of the run did it first.
                return Ok(true);
            }
            self.append(self.services.switch_event(&now, to, cause)?)?;
        }
        tracing::info!(execution = %self.id, %from, %to, ?cause, "the run changes account");
        self.services.scheduler.move_quota(&self.id, from, to);
        self.services.restore_account(to);
        Ok(true)
    }

    /// Whether the run goes on under another account now that nothing is left of `from`:
    /// somebody chose one, or the person allowed the next one.
    pub fn leave_account(&self, from: &QuotaKey) -> Result<bool, EngineError> {
        if self.account(from.harness).key != *from {
            return Ok(true);
        }
        match self.services.next_account(from) {
            Some(next) => {
                self.switch_account(from, &next, SwitchCause::Exhausted)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Whether `from` is not, or need not be, the account of the run any more.
    fn has_left(&self, from: &QuotaKey) -> bool {
        self.account(from.harness).key != *from
            || (self.services.quota.is_paused(from) && self.services.next_account(from).is_some())
    }

    pub async fn account_left(&self, from: &QuotaKey) {
        let quota = &self.services.quota;
        quota.until(|| self.has_left(from).then_some(())).await;
    }

    /// Nothing is left of `account`: until it is worth another try (`false`), or the run can
    /// go on under another one (`true`).
    pub async fn wait_credit(&self, account: &QuotaKey) -> bool {
        let quota = &self.services.quota;
        quota
            .until(|| {
                if self.has_left(account) {
                    Some(true)
                } else {
                    (!quota.is_paused(account)).then_some(false)
                }
            })
            .await
    }

    /// The account chosen for the run was removed since: the journal says which one replaces
    /// it.
    pub fn settle_account(&self, account: &Working) -> Result<(), EngineError> {
        let harness = account.key.harness;
        let _switching = lock(&self.services.quota.switching);
        let pinned = self
            .journal
            .with_state(|s| s.accounts.get(harness).cloned());
        let gone = |p: &AccountInUse| {
            let key = key_of(harness, p.account.as_ref());
            self.services.known(key).is_none()
        };
        let Some(pinned) = pinned.filter(gone) else {
            return Ok(());
        };
        let from = Working {
            key: key_of(harness, pinned.account.as_ref()),
            named: pinned.account,
            env: Default::default(),
            switched: false,
        };
        let event = self
            .services
            .switch_event(&from, &account.key, SwitchCause::Removed)?;
        self.append(event)
    }
}
