//! The accounts of the harnesses, what is left of each one, and which one works (spec §14,
//! "Subscription gauge" and "Several accounts"). The types are the ones of the service:
//! [`honeypot_core::accounts`]. An account is named by its quota: `claude`, `claude/work`.

use honeypot_core::accounts::AccountsView;
use honeypot_core::{ChatId, ExecutionId, HarnessKind};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, api};

/// What became of an account to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountRemoval {
    Removed,
    /// Nothing changed: this work still goes on under it.
    InUse(Vec<AccountUse>),
}

/// Work that goes on under an account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccountUse {
    pub kind: AccountUseKind,
    /// The task or the chat.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountUseKind {
    Task,
    Chat,
    /// The concierge, or something a newer service knows.
    #[serde(other)]
    Concierge,
}

/// Defaults answer "not found" (clients that do not know them).
pub trait AccountsClient {
    fn accounts(&self) -> ClientResult<AccountsView> {
        Err(unknown())
    }

    /// Asks every harness for its limits; the answers come later, as changes.
    fn refresh_accounts(&self) -> ClientResult<AccountsView> {
        Err(unknown())
    }

    /// The warning of these windows ([`honeypot_core::limits::LimitReading::period`]) does not
    /// come back before their reset.
    fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> ClientResult<AccountsView> {
        let _ = (quota, periods);
        Err(unknown())
    }

    /// Answers the quota of the new account. Nobody is signed in to it yet.
    fn add_account(&self, harness: HarnessKind, name: &str) -> ClientResult<String> {
        let _ = (harness, name);
        Err(unknown())
    }

    fn rename_account(&self, quota: &str, name: &str) -> ClientResult<AccountsView> {
        let _ = (quota, name);
        Err(unknown())
    }

    /// Signs out, then deletes the folder HoneyPot made for the account.
    fn remove_account(&self, quota: &str) -> ClientResult<AccountRemoval> {
        let _ = quota;
        Err(unknown())
    }

    /// New agents and chats work under it.
    fn set_default_account(&self, quota: &str) -> ClientResult<AccountsView> {
        let _ = quota;
        Err(unknown())
    }

    /// One place up or down in the order an automatic switch follows.
    fn move_account(&self, quota: &str, up: bool) -> ClientResult<AccountsView> {
        let _ = (quota, up);
        Err(unknown())
    }

    fn sign_out_account(&self, quota: &str) -> ClientResult<AccountsView> {
        let _ = quota;
        Err(unknown())
    }

    /// An agent whose account has nothing left goes on under the next one by itself.
    fn set_auto_switch(&self, harness: HarnessKind, on: bool) -> ClientResult<AccountsView> {
        let _ = (harness, on);
        Err(unknown())
    }

    /// The agents of this run go on under `to`, each at the end of its turn.
    fn switch_run_account(&self, execution: &ExecutionId, to: &str) -> ClientResult<()> {
        let _ = (execution, to);
        Err(unknown())
    }

    fn switch_chat_account(&self, chat: &ChatId, to: &str) -> ClientResult<()> {
        let _ = (chat, to);
        Err(unknown())
    }
}

fn unknown() -> ClientError {
    ClientError::NotFound("accounts".into())
}

// ---------------------------------------------------------------- HTTP

fn account_path(quota: &str) -> String {
    format!("/accounts/{}", segment(quota))
}

impl HttpClient {
    fn change_accounts(
        &self,
        method: Method,
        path: &str,
        body: Json,
    ) -> ClientResult<AccountsView> {
        let text = self.send(method, path, Some(&body))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }
}

/// Reads the answer to a removal: done, refused because of some work, or an error.
fn removal((status, text): (u16, String)) -> ClientResult<AccountRemoval> {
    if (200..300).contains(&status) {
        return Ok(AccountRemoval::Removed);
    }
    let body: Json = serde_json::from_str(&text).unwrap_or(Json::Null);
    if body["error"]["code"] == "account_in_use" {
        let used_by = body["error"]["used_by"].clone();
        return Ok(AccountRemoval::InUse(
            serde_json::from_value(used_by).unwrap_or_default(),
        ));
    }
    Err(api::error_from(status, &text))
}

impl AccountsClient for HttpClient {
    fn accounts(&self) -> ClientResult<AccountsView> {
        self.get("/accounts")
    }

    fn refresh_accounts(&self) -> ClientResult<AccountsView> {
        self.post("/accounts/refresh", &json!({}))
    }

    fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> ClientResult<AccountsView> {
        self.post(
            "/accounts/warnings/close",
            &json!({ "quota": quota, "periods": periods }),
        )
    }

    fn add_account(&self, harness: HarnessKind, name: &str) -> ClientResult<String> {
        #[derive(Deserialize)]
        struct Added {
            quota: String,
        }
        let path = format!("/harnesses/{harness}/accounts");
        let added: Added = self.post(&path, &json!({ "name": name }))?;
        Ok(added.quota)
    }

    fn rename_account(&self, quota: &str, name: &str) -> ClientResult<AccountsView> {
        let body = json!({ "name": name });
        self.change_accounts(Method::PATCH, &account_path(quota), body)
    }

    fn remove_account(&self, quota: &str) -> ClientResult<AccountRemoval> {
        removal(self.send_raw(Method::DELETE, &account_path(quota), None)?)
    }

    fn set_default_account(&self, quota: &str) -> ClientResult<AccountsView> {
        self.post(&format!("{}/default", account_path(quota)), &json!({}))
    }

    fn move_account(&self, quota: &str, up: bool) -> ClientResult<AccountsView> {
        self.post(
            &format!("{}/move", account_path(quota)),
            &json!({ "up": up }),
        )
    }

    fn sign_out_account(&self, quota: &str) -> ClientResult<AccountsView> {
        self.post(&format!("{}/sign-out", account_path(quota)), &json!({}))
    }

    fn set_auto_switch(&self, harness: HarnessKind, on: bool) -> ClientResult<AccountsView> {
        let path = format!("/harnesses/{harness}/auto-switch");
        self.change_accounts(Method::PUT, &path, json!({ "on": on }))
    }

    fn switch_run_account(&self, execution: &ExecutionId, to: &str) -> ClientResult<()> {
        let path = format!("/executions/{}/account", segment(execution.as_str()));
        self.send(Method::POST, &path, Some(&json!({ "to": to })))?;
        Ok(())
    }

    fn switch_chat_account(&self, chat: &ChatId, to: &str) -> ClientResult<()> {
        let path = format!("/chats/{}/account", segment(chat.as_str()));
        self.send(Method::POST, &path, Some(&json!({ "to": to })))?;
        Ok(())
    }
}

// ---------------------------------------------------------------- cache

impl AccountsClient for CachedClient {
    fn accounts(&self) -> ClientResult<AccountsView> {
        self.read(Key::Accounts, |v| match v {
            Value::Accounts(x) => Some(x.as_ref().clone()),
            _ => None,
        })
    }

    fn refresh_accounts(&self) -> ClientResult<AccountsView> {
        self.wrote(self.inner().refresh_accounts())
    }

    fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> ClientResult<AccountsView> {
        self.wrote(self.inner().close_limit_warnings(quota, periods))
    }

    fn add_account(&self, harness: HarnessKind, name: &str) -> ClientResult<String> {
        self.wrote(self.inner().add_account(harness, name))
    }

    fn rename_account(&self, quota: &str, name: &str) -> ClientResult<AccountsView> {
        self.wrote(self.inner().rename_account(quota, name))
    }

    fn remove_account(&self, quota: &str) -> ClientResult<AccountRemoval> {
        self.wrote(self.inner().remove_account(quota))
    }

    fn set_default_account(&self, quota: &str) -> ClientResult<AccountsView> {
        self.wrote(self.inner().set_default_account(quota))
    }

    fn move_account(&self, quota: &str, up: bool) -> ClientResult<AccountsView> {
        self.wrote(self.inner().move_account(quota, up))
    }

    fn sign_out_account(&self, quota: &str) -> ClientResult<AccountsView> {
        self.wrote(self.inner().sign_out_account(quota))
    }

    fn set_auto_switch(&self, harness: HarnessKind, on: bool) -> ClientResult<AccountsView> {
        self.wrote(self.inner().set_auto_switch(harness, on))
    }

    fn switch_run_account(&self, execution: &ExecutionId, to: &str) -> ClientResult<()> {
        self.wrote(self.inner().switch_run_account(execution, to))
    }

    fn switch_chat_account(&self, chat: &ChatId, to: &str) -> ClientResult<()> {
        self.wrote(self.inner().switch_chat_account(chat, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_removal_says_what_uses_the_account() {
        let refused = r#"{"error":{"code":"account_in_use","message":"m","used_by":[
            {"kind":"task","id":"t-1","title":"Fix it"},{"kind":"concierge"}]}}"#;
        let AccountRemoval::InUse(uses) = removal((409, refused.into())).unwrap() else {
            panic!("removed");
        };
        assert_eq!(uses[0].kind, AccountUseKind::Task);
        assert_eq!(uses[0].title.as_deref(), Some("Fix it"));
        assert_eq!(
            (uses[1].kind, &uses[1].id),
            (AccountUseKind::Concierge, &None)
        );
        assert_eq!(removal((200, "{}".into())), Ok(AccountRemoval::Removed));
        let other = r#"{"error":{"code":"machine_account","message":"m"}}"#;
        assert!(removal((409, other.into())).is_err());
    }

    #[test]
    fn the_quota_of_an_added_account_is_one_part_of_the_address() {
        assert_eq!(account_path("claude/work"), "/accounts/claude%2Fwork");
    }
}
