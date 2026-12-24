//! What the person does with the accounts of a harness: add one, name it, put it in order, make
//! it the default one, sign out of it, remove it.

use std::sync::Arc;

use honeypot_core::{ChatId, ExecutionId, HarnessKind, ProjectId};
use honeypot_engine::AccountUser;
use honeypot_engine::scheduler::QuotaKey;
use honeypot_harness::account::HarnessAccount;
use honeypot_store::{AccountBook, AccountsError};
use serde_json::{Value, json};

use crate::core::{Core, Frame, lock};
use crate::error::{ApiError, ApiResult};

impl Core {
    /// `None`: an account nobody knows. A harness without several accounts has the one of the
    /// machine.
    pub fn knows_account(&self, key: &QuotaKey) -> bool {
        key.account.is_none() || self.accounts.login(key).is_some()
    }

    fn accounts_moved(&self) {
        // Those who wait for credit look again.
        self.engine.accounts_changed();
        self.publish(Frame::AccountsChanged);
    }

    /// Changes the accounts of `harness`.
    fn change_accounts<T>(
        &self,
        harness: HarnessKind,
        change: impl FnOnce(&mut AccountBook) -> Result<T, AccountsError>,
    ) -> ApiResult<T> {
        self.holds_several(harness)?;
        let changed = change(&mut self.accounts.book())?;
        self.accounts_moved();
        Ok(changed)
    }

    fn holds_several(&self, harness: HarnessKind) -> ApiResult<()> {
        match self.accounts.machine_login(harness) {
            Some(_) => Ok(()),
            None => Err(ApiError::invalid(
                "accounts_unsupported",
                format!("{harness} keeps one account on this machine"),
            )),
        }
    }

    /// Adds an account nobody is signed in to yet.
    pub fn add_account(&self, harness: HarnessKind, name: &str) -> ApiResult<QuotaKey> {
        let id = self.change_accounts(harness, |book| book.add(harness, name))?;
        let key = QuotaKey::account(harness, &id);
        self.accounts.set_signed_in(&key, Some(false));
        tracing::info!(account = %key, "account added");
        Ok(key)
    }

    pub fn rename_account(&self, key: &QuotaKey, name: &str) -> ApiResult<()> {
        self.change_accounts(key.harness, |book| {
            book.rename(key.harness, key.account.as_deref(), name)
        })
    }

    pub fn set_default_account(&self, key: &QuotaKey) -> ApiResult<()> {
        self.change_accounts(key.harness, |book| {
            book.set_default(key.harness, key.account.as_deref())
        })
    }

    /// One place up or down in the order of the automatic switch.
    pub fn shift_account(&self, key: &QuotaKey, up: bool) -> ApiResult<()> {
        self.change_accounts(key.harness, |book| {
            book.shift(key.harness, key.account.as_deref(), up)
        })
    }

    pub fn set_auto_switch(&self, harness: HarnessKind, on: bool) -> ApiResult<()> {
        self.change_accounts(harness, |book| book.set_auto_switch(harness, on))
    }

    /// Signs out with the command of the harness.
    pub async fn sign_out_account(&self, key: &QuotaKey) -> ApiResult<()> {
        let login = self.login_of(key)?;
        self.check_unused(key)?;
        login.sign_out().await.map_err(|e| {
            ApiError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "sign_out_failed",
                e.to_string(),
            )
        })?;
        self.look_at_sign_in(key).await;
        Ok(())
    }

    /// Signs out of an added account and deletes its folder.
    pub async fn remove_account(&self, key: &QuotaKey) -> ApiResult<()> {
        let id = key.account.as_deref().ok_or(AccountsError::Machine)?;
        let login = self.login_of(key)?;
        let folder = self.accounts.folder(key).ok_or(AccountsError::Unknown)?;
        self.check_unused(key)?;
        // First, so that no agent starts under it meanwhile.
        self.change_accounts(key.harness, |book| book.remove(key.harness, Some(id)))?;
        if login.signed_in().await != Some(false)
            && let Err(e) = login.sign_out().await
        {
            // The folder holds the sign-in, and goes away.
            tracing::warn!(account = %key, error = %e, "cannot sign out of a removed account");
        }
        let removed = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await;
        if let Ok(Err(e)) = removed {
            tracing::warn!(account = %key, error = %e, "the folder of a removed account stays");
        }
        self.accounts.levels().remove(&key.to_string());
        lock(&self.accounts.added).remove(key);
        lock(&self.accounts.signed_in).remove(key);
        tracing::info!(account = %key, "account removed");
        self.publish(Frame::AccountsChanged);
        Ok(())
    }

    /// How to sign in to `key`.
    pub fn login_of(&self, key: &QuotaKey) -> ApiResult<Arc<HarnessAccount>> {
        if self.accounts.machine_login(key.harness).is_none() {
            return Err(ApiError::invalid(
                "sign_in_unsupported",
                format!("{} has its own sign-in", key.harness),
            ));
        }
        Ok(self.accounts.login(key).ok_or(AccountsError::Unknown)?)
    }

    /// Asks again whether somebody is signed in, and what is left of the account.
    pub async fn look_at_sign_in(&self, key: &QuotaKey) {
        let Some(login) = self.accounts.login(key) else {
            return;
        };
        login.forget().await;
        let signed_in = login.signed_in().await;
        self.accounts.set_signed_in(key, signed_in);
        if signed_in == Some(false) {
            self.accounts.levels().signed_out(&key.to_string());
        }
        self.accounts_moved();
    }

    /// Refuses to take an account away from the work that runs under it.
    fn check_unused(&self, key: &QuotaKey) -> ApiResult<()> {
        let users = self.engine.account_users(key);
        if users.is_empty() {
            return Ok(());
        }
        let used_by: Vec<Value> = users.into_iter().map(|user| self.user_view(user)).collect();
        Err(ApiError::conflict(
            "account_in_use",
            format!("{} still use {key}", used_by.len()),
        )
        .with("used_by", used_by))
    }

    fn user_view(&self, user: AccountUser) -> Value {
        match user {
            AccountUser::Execution { execution, .. } => {
                let (task, title) = self.task_of(&execution);
                json!({ "kind": "task", "id": task, "title": title })
            }
            AccountUser::Chat { project, chat } => {
                let title = self.chat_title(&project, &chat);
                json!({ "kind": "chat", "id": chat, "title": title })
            }
            AccountUser::Other => json!({ "kind": "concierge" }),
        }
    }

    fn task_of(&self, execution: &ExecutionId) -> (Option<String>, Option<String>) {
        let Some(exec) = self.exec_ref(execution) else {
            return (None, None);
        };
        let title = self.board().tasks.get(&exec.task).map(|t| t.title.clone());
        (Some(exec.task.to_string()), title)
    }

    fn chat_title(&self, project: &ProjectId, chat: &ChatId) -> Option<String> {
        let state = self.project_state(project).ok()?;
        state.chats.get(chat)?.title.clone()
    }
}
