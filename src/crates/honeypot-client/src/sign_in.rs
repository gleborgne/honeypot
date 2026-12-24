//! The sign-in to an account of a harness (`claude`, `claude/work`), asked from the app:
//! Claude Code and Codex have one.
//!
//! [`SignInClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/sign_in.rs`.

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult};

/// Where the sign-in to a harness stands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct SignInStatus {
    /// `None`: cannot tell.
    #[serde(default)]
    pub signed_in: Option<bool>,
    /// What authenticates the harness instead of a sign-in; signing in changes nothing then.
    #[serde(default)]
    pub external: Option<ExternalAuth>,
    /// The app can start a sign-in.
    #[serde(default)]
    pub can_sign_in: bool,
    /// Agents and chats that wait for the sign-in; they go on by themselves after it.
    #[serde(default)]
    pub waiting_agents: usize,
    /// The sign-in asked last.
    #[serde(default)]
    pub flow: SignInFlow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalAuth {
    ApiKey,
    Gateway,
    OauthToken,
    Bedrock,
    Vertex,
    /// One this app does not know (a newer service).
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct SignInFlow {
    pub state: SignInState,
    /// The address to open when the browser did not open by itself.
    pub url: Option<String>,
    /// The harness asks for the code the site showed.
    pub needs_code: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInState {
    /// None was asked since the service started.
    #[default]
    Idle,
    Running,
    Succeeded,
    Failed,
    /// Given up after 10 minutes.
    TimedOut,
    Cancelled,
}

/// The calls on the sign-in to an account, named by its quota. Defaults answer "not found" (clients that do
/// not know them).
pub trait SignInClient {
    fn sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        Err(ClientError::NotFound(harness.into()))
    }
    /// Starts it: the harness opens the browser itself. `sign_in_running` when one runs for
    /// this harness.
    fn start_sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        Err(ClientError::NotFound(harness.into()))
    }
    /// Gives the running sign-in the code the site showed.
    fn submit_sign_in_code(&self, harness: &str, code: &str) -> ClientResult<()> {
        let _ = code;
        Err(ClientError::NotFound(harness.into()))
    }
    /// Gives up the running sign-in, if any.
    fn cancel_sign_in(&self, harness: &str) -> ClientResult<()> {
        Err(ClientError::NotFound(harness.into()))
    }
}

// ---------------------------------------------------------------- HTTP

fn sign_in_path(harness: &str) -> String {
    format!("/harnesses/{}/sign-in", segment(harness))
}

impl SignInClient for HttpClient {
    fn sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        self.get(&sign_in_path(harness))
    }

    fn start_sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        let text = self.send(Method::POST, &sign_in_path(harness), Some(&json!({})))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn submit_sign_in_code(&self, harness: &str, code: &str) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/code", sign_in_path(harness)),
            Some(&json!({ "code": code })),
        )?;
        Ok(())
    }

    fn cancel_sign_in(&self, harness: &str) -> ClientResult<()> {
        self.send(Method::DELETE, &sign_in_path(harness), None)?;
        Ok(())
    }
}

// ---------------------------------------------------------------- cache

impl SignInClient for CachedClient {
    fn sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        self.read(Key::SignIn(harness.to_owned()), |v| match v {
            Value::SignIn(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn start_sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        self.wrote(self.inner().start_sign_in(harness))
    }

    fn submit_sign_in_code(&self, harness: &str, code: &str) -> ClientResult<()> {
        self.wrote(self.inner().submit_sign_in_code(harness, code))
    }

    fn cancel_sign_in(&self, harness: &str) -> ClientResult<()> {
        self.wrote(self.inner().cancel_sign_in(harness))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_sign_in_is_read() {
        let status: SignInStatus = serde_json::from_str(
            r#"{"harness":"claude","signed_in":false,"external":null,"can_sign_in":true,
                "waiting_agents":2,
                "flow":{"state":"running","url":"https://example.test/a","needs_code":true}}"#,
        )
        .unwrap();
        assert_eq!(status.signed_in, Some(false));
        assert_eq!(status.waiting_agents, 2);
        assert_eq!(status.flow.state, SignInState::Running);
        assert_eq!(status.flow.url.as_deref(), Some("https://example.test/a"));
        assert!(status.can_sign_in && status.flow.needs_code);
    }

    #[test]
    fn an_api_key_leaves_nothing_to_sign_in() {
        let status: SignInStatus = serde_json::from_str(
            r#"{"harness":"claude","signed_in":null,"external":"api_key","can_sign_in":false,
                "waiting_agents":0,"flow":{"state":"idle","url":null,"needs_code":false}}"#,
        )
        .unwrap();
        assert_eq!(status.external, Some(ExternalAuth::ApiKey));
        assert_eq!((status.signed_in, status.can_sign_in), (None, false));

        let newer: SignInStatus = serde_json::from_str(r#"{"external":"passkey"}"#).unwrap();
        assert_eq!(newer.external, Some(ExternalAuth::Other));
    }
}
