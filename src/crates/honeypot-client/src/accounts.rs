//! The accounts of the harnesses and what is left of each one (spec §14, "Subscription gauge").
//! The types are the ones of the service: [`honeypot_core::accounts`].

use honeypot_core::accounts::AccountsView;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::HttpClient;
use super::{ClientError, ClientResult};

/// Defaults answer "not found" (clients that do not know them).
pub trait AccountsClient {
    fn accounts(&self) -> ClientResult<AccountsView> {
        Err(ClientError::NotFound("accounts".into()))
    }

    /// Asks every harness for its limits; the answers come later, as changes.
    fn refresh_accounts(&self) -> ClientResult<AccountsView> {
        Err(ClientError::NotFound("accounts".into()))
    }

    /// The warning of these windows ([`honeypot_core::limits::LimitReading::period`]) does not
    /// come back before their reset.
    fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> ClientResult<AccountsView> {
        let _ = periods;
        Err(ClientError::NotFound(quota.into()))
    }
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
}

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
}
