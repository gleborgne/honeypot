//! The accounts the agents work under. The service keeps them; the engine asks which one to
//! take, says what it learns of them, and changes the one of a run or a chat.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};

use honeypot_core::projection::AccountInUse;
use honeypot_core::{
    AccountRef, AccountSwitched, ChatId, ExecutionEvent, ExecutionId, HarnessKind, LimitReport,
    ProjectId, SwitchCause,
};
use honeypot_store::TaskLayout;
use jiff::Timestamp;

use crate::error::EngineError;
use crate::execution::Engine;
use crate::execution::ctx::Services;
use crate::journal::Journal;
use crate::scheduler::QuotaKey;
use crate::sync::lock;

/// How an agent works under an account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountUse {
    /// `None`: the sign-in of the machine.
    pub name: Option<String>,
    /// What tells the harness to use it.
    pub env: BTreeMap<String, String>,
}

/// What keeps the accounts, injected by the service.
pub trait AccountHost: Send + Sync {
    /// A harness said what is left of the subscription of an account.
    fn limits_read(&self, account: &QuotaKey, report: LimitReport);

    /// The account new work starts under.
    fn default_account(&self, harness: HarnessKind) -> QuotaKey {
        QuotaKey::harness(harness)
    }

    /// `None`: it is not there any more.
    fn account(&self, account: &QuotaKey) -> Option<AccountUse> {
        account.account.is_none().then(AccountUse::default)
    }

    /// The account to go on with when nothing is left of `from`. `None`: the person did not
    /// allow it, or nothing is left of the others either. `paused`: the accounts an agent found
    /// empty, and when.
    fn next_account(
        &self,
        _from: &QuotaKey,
        _paused: &[(QuotaKey, Timestamp)],
    ) -> Option<QuotaKey> {
        None
    }

    /// Makes the conversation `session` of `from` known to `to`. `false`: it cannot be.
    fn carry(&self, _session: &str, _from: &QuotaKey, _to: &QuotaKey) -> std::io::Result<bool> {
        Ok(false)
    }
}

/// The account of a session.
#[derive(Debug, Clone)]
pub(crate) struct Working {
    pub key: QuotaKey,
    /// For the journal. `None`: the sign-in of the machine.
    pub named: Option<AccountRef>,
    pub env: BTreeMap<String, String>,
    /// The work was under another account before.
    pub switched: bool,
}

impl Working {
    /// `claude`, or `claude (Work)`.
    pub fn label(&self) -> String {
        match &self.named {
            Some(account) => format!("{} ({})", self.key.harness, account.name),
            None => self.key.harness.to_string(),
        }
    }
}

/// Who works under an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountUser {
    Execution {
        project: ProjectId,
        execution: ExecutionId,
    },
    Chat {
        project: ProjectId,
        chat: ChatId,
    },
    /// An agent that belongs to none of them (the concierge).
    Other,
}

/// The key of what a journal names.
pub(crate) fn key_of(harness: HarnessKind, account: Option<&AccountRef>) -> QuotaKey {
    QuotaKey {
        harness,
        account: account.map(|a| a.id.clone()),
    }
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

    pub fn known(&self, key: QuotaKey) -> Option<Working> {
        let found = match self.account_host() {
            Some(host) => host.account(&key)?,
            None => key.account.is_none().then(AccountUse::default)?,
        };
        Some(Working {
            named: key.account.clone().map(|id| AccountRef {
                name: found.name.unwrap_or_else(|| id.clone()),
                id,
            }),
            env: found.env,
            switched: false,
            key,
        })
    }

    /// The account to work under: `pinned`, as long as it exists, else the default one.
    pub fn working(&self, harness: HarnessKind, pinned: Option<&AccountInUse>) -> Working {
        let chosen = pinned.and_then(|p| self.known(key_of(harness, p.account.as_ref())));
        let gone = pinned.is_some() && chosen.is_none();
        let account = chosen
            .or_else(|| self.known(self.account_host()?.default_account(harness)))
            .unwrap_or_else(|| Working {
                key: QuotaKey::harness(harness),
                named: None,
                env: BTreeMap::new(),
                switched: false,
            });
        Working {
            switched: gone || pinned.is_some_and(|p| p.switched),
            ..account
        }
    }

    /// The account of work that has none yet: the default one, or the next when nothing is
    /// left of it and the person allows it.
    pub fn account_now(&self, harness: HarnessKind) -> Working {
        let account = self.working(harness, None);
        if !self.quota.is_paused(&account.key) {
            return account;
        }
        self.next_account(&account.key)
            .and_then(|next| self.known(next))
            .unwrap_or(account)
    }

    pub fn next_account(&self, from: &QuotaKey) -> Option<QuotaKey> {
        self.account_host()?
            .next_account(from, &self.quota.paused())
            .filter(|next| next != from)
    }

    /// Whether the conversation `session` can go on under `to`.
    pub async fn carry(&self, session: &str, from: &QuotaKey, to: &QuotaKey) -> bool {
        let Some(host) = self.account_host() else {
            return false;
        };
        let (session, from, to) = (session.to_owned(), from.clone(), to.clone());
        let carried = tokio::task::spawn_blocking(move || host.carry(&session, &from, &to)).await;
        match carried {
            Ok(Ok(carried)) => carried,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "the conversation cannot follow to another account");
                false
            }
            Err(e) => {
                tracing::warn!(error = %e, "carrying a conversation");
                false
            }
        }
    }

    /// The account is worth another try.
    pub fn restore_account(&self, account: &QuotaKey) {
        self.scheduler.restore_quota(account);
        self.quota.restore(account);
    }

    /// The event that moves work from `from` to `to`.
    pub fn switch_event(
        &self,
        from: &Working,
        to: &QuotaKey,
        cause: SwitchCause,
    ) -> Result<ExecutionEvent, EngineError> {
        let to = self
            .known(to.clone())
            .ok_or_else(|| EngineError::UnknownAccount(to.to_string()))?;
        Ok(ExecutionEvent::AccountSwitched(AccountSwitched {
            harness: to.key.harness,
            from: from.named.clone(),
            to: to.named,
            cause,
        }))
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

    /// The accounts, or what the person allows with them, changed: those who wait for credit
    /// look again.
    pub fn accounts_changed(&self) {
        self.services.quota.changed();
    }

    /// The account an agent of `harness` would start under now.
    pub fn account_for_new_work(&self, harness: HarnessKind) -> QuotaKey {
        self.services.account_now(harness).key
    }

    /// `account` is worth another try: its agents go on.
    pub fn restore_account(&self, account: &QuotaKey) {
        self.services.restore_account(account);
    }

    /// The accounts an agent found without credit, since when.
    pub fn exhausted_accounts(&self) -> Vec<(QuotaKey, Timestamp)> {
        self.services.quota.paused()
    }

    /// The live runs and chats that work under `account`.
    pub fn account_users(&self, account: &QuotaKey) -> Vec<AccountUser> {
        let harness = account.harness;
        let mut users: Vec<AccountUser> = lock(&self.services.executions)
            .values()
            .filter(|ctx| {
                ctx.journal.with_state(|s| {
                    s.accounts
                        .get(harness)
                        .is_some_and(|a| key_of(harness, a.account.as_ref()) == *account)
                })
            })
            .map(|ctx| AccountUser::Execution {
                project: ctx.project.clone(),
                execution: ctx.id.clone(),
            })
            .collect();
        users.extend(self.services.chats.users_of(account));
        if users.is_empty() {
            let runs = self.services.scheduler.inspect(|s| {
                s.quota_usage()
                    .iter()
                    .any(|u| u.quota == *account && u.running + u.waiting > 0)
            });
            if runs {
                users.push(AccountUser::Other);
            }
        }
        users
    }

    /// The agents of `to`'s harness in a run go on under `to`, each at the end of its turn.
    /// `false`: they already do. A run that does not work takes it when it goes on.
    pub fn switch_account(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
        to: &QuotaKey,
    ) -> Result<bool, EngineError> {
        let services = &self.services;
        if let Some(ctx) = services.execution(execution) {
            let from = ctx.account(to.harness);
            return ctx.switch_account(&from.key, to, SwitchCause::Human);
        }
        let _guard = lock(&services.reopening);
        if services.execution(execution).is_some() {
            return Err(EngineError::Talking(execution.clone()));
        }
        let path = folder.run_events(execution);
        if !path.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let journal = Journal::open(&path, execution.clone(), services.events.clone())?;
        let pinned = journal.with_state(|s| s.accounts.get(to.harness).cloned());
        let from = services.working(to.harness, pinned.as_ref());
        if from.key == *to {
            return Ok(false);
        }
        journal.append(services.switch_event(&from, to, SwitchCause::Human)?)?;
        services.restore_account(to);
        Ok(true)
    }
}
