//! HTTP + WebSocket client of the local HoneyPot service (`honeypot-service/API.md`).
//!
//! Same approach as the `honeypot` CLI: `reqwest` on a tokio runtime, `Authorization: Bearer`,
//! the URL from `HONEYPOT_PORT` (default 7420) and the token from the data folder
//! (`HONEYPOT_DATA_DIR` or the user data folder), unless `--url` / `--token` override them.
//!
//! Every method **blocks** until the service answers: call them off the UI thread (the UI goes
//! through [`super::cache::CachedClient`]). The client owns its runtime, which also runs the
//! WebSocket of [`ServiceClient::subscribe`].
//!
//! Gap of the API v1, degraded here: a launch planned "when the quota comes back" is not in the
//! service: only a launch at a given time is.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_core::ExecutionId;
use honeypot_store::DataLayout;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::api::{self, ApiExecution};
use super::machine::{ServiceInfo, Trouble, read_info};
use super::*;
use definitions::ByName;

mod definitions;
mod lookups;
mod recent_transcripts;
mod review;
mod service;

/// Default port of the local API (`honeypot_service::DEFAULT_PORT`).
pub const DEFAULT_PORT: u16 = 7420;

/// Where the service listens and how to authenticate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceAddress {
    pub base_url: String,
    /// Given on the command line; otherwise read from `token_file`.
    pub token: Option<String>,
    pub token_file: Option<PathBuf>,
}

impl ServiceAddress {
    /// Same discovery as the CLI. `url` and `token` (command line) win over the environment.
    pub fn discover(url: Option<String>, token: Option<String>) -> Self {
        Self::resolve(
            url,
            token,
            std::env::var("HONEYPOT_PORT").ok(),
            std::env::var_os("HONEYPOT_DATA_DIR").map(PathBuf::from),
            DataLayout::default_location(),
        )
    }

    fn resolve(
        url: Option<String>,
        token: Option<String>,
        port_env: Option<String>,
        data_dir_env: Option<PathBuf>,
        default_layout: Option<DataLayout>,
    ) -> Self {
        let base_url = url.unwrap_or_else(|| {
            let port = port_env
                .and_then(|p| p.trim().parse::<u16>().ok())
                .unwrap_or(DEFAULT_PORT);
            format!("http://127.0.0.1:{port}")
        });
        let layout = data_dir_env.map(DataLayout::new).or(default_layout);
        Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.filter(|t| !t.trim().is_empty()),
            token_file: layout.map(|l| l.api_token_file()),
        }
    }
}

/// How long a call may take, unless it asks for more.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a service may take to say who it is.
const INFO_TIMEOUT: Duration = Duration::from_secs(10);

pub struct HttpClient {
    base_url: String,
    fixed_token: Option<String>,
    token_file: Option<PathBuf>,
    /// Token read from `token_file`, read again after a 401 (the service may have been reset).
    file_token: Mutex<String>,
    http: reqwest::Client,
    runtime: tokio::runtime::Runtime,
    /// `false` while the service must not be talked to ([`Self::behind`]).
    door: Option<Arc<AtomicBool>>,
    pub(crate) peer: Option<crate::ws::Peer>,
    /// Ended executions do not change: fetched once.
    finished: Mutex<Recent<ApiExecution, 128>>,
    /// Log of each execution, read incrementally from its journal.
    logs: Mutex<Recent<Arc<Mutex<ExecLog>>, 16>>,
    transcripts: Mutex<recent_transcripts::Pages>,
    definitions: Arc<definitions::Definitions>,
}

/// Small working sets. Readers of an evicted log retain their own cursor and data.
struct Recent<T, const LIMIT: usize>(VecDeque<(ExecutionId, T)>);

impl<T, const LIMIT: usize> Default for Recent<T, LIMIT> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T, const LIMIT: usize> Recent<T, LIMIT> {
    fn remove(&mut self, id: &ExecutionId) -> Option<(ExecutionId, T)> {
        let index = self.0.iter().position(|(key, _)| key == id)?;
        self.0.remove(index)
    }
    fn get(&mut self, id: &ExecutionId) -> Option<&T> {
        let entry = self.remove(id)?;
        self.0.push_front(entry);
        self.0.front().map(|(_, value)| value)
    }
    fn insert(&mut self, id: ExecutionId, value: T) {
        self.remove(&id);
        self.0.push_front((id, value));
        self.0.truncate(LIMIT);
    }
}

/// What the client keeps of an execution's journal.
#[derive(Default)]
struct ExecLog {
    /// Last journal `seq` read.
    seq: u64,
    entries: Vec<LogEntry>,
    /// Tool calls per agent (the cockpit lanes).
    activity: api::AgentActivity,
}

impl HttpClient {
    pub fn new(address: ServiceAddress) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("honeypot-http")
            .enable_all()
            .build()
            .expect("tokio runtime of the HTTP client");
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("HTTP client");
        Self {
            base_url: address.base_url,
            fixed_token: address.token,
            token_file: address.token_file,
            file_token: Mutex::new(String::new()),
            http,
            runtime,
            door: None,
            peer: None,
            finished: Mutex::default(),
            logs: Mutex::default(),
            transcripts: Mutex::default(),
            definitions: Arc::default(),
        }
    }

    /// A client that talks only while `door` is `true`; closed, its calls fail at once. The one
    /// who opens it knows who is at the other end ([`super::link`]).
    pub fn behind(address: ServiceAddress, door: Arc<AtomicBool>) -> Self {
        Self {
            door: Some(door),
            ..Self::new(address)
        }
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let request = self.http.request(method, self.url(path));
        match &self.peer {
            Some(peer) => request.header("x-honeypot-machine", &peer.id),
            None => request,
        }
    }

    /// Who answers there, whatever the door.
    pub fn info(&self) -> Result<ServiceInfo, Trouble> {
        let request = self
            .http
            .get(self.url("/info"))
            .timeout(INFO_TIMEOUT)
            .bearer_auth(self.token());
        let answer = self.runtime.block_on(async {
            let response = request.send().await?;
            let status = response.status().as_u16();
            Ok::<_, reqwest::Error>((status, response.text().await?))
        });
        let (status, body) = answer.map_err(|_| Trouble::Silent)?;
        read_info(status, &body)
    }

    fn check_door(&self) -> ClientResult<()> {
        match &self.door {
            Some(door) if !door.load(Ordering::SeqCst) => Err(self.unavailable()),
            _ => Ok(()),
        }
    }

    fn unavailable(&self) -> ClientError {
        ClientError::Unavailable(self.base_url.clone())
    }

    /// Why a request got no answer. A tunnel with nobody behind takes the call, then hangs up.
    fn unsent(&self, error: &reqwest::Error) -> ClientError {
        if error.is_connect() || error.is_timeout() || error.is_request() {
            self.unavailable()
        } else {
            ClientError::BadResponse(error.to_string())
        }
    }

    fn token(&self) -> String {
        if let Some(token) = &self.fixed_token {
            return token.clone();
        }
        let mut cached = lock(&self.file_token);
        if cached.is_empty() {
            *cached = read_token(self.token_file.as_ref());
        }
        cached.clone()
    }

    /// Reads the token file again; `true` if the token changed.
    fn reload_token(&self) -> bool {
        if self.fixed_token.is_some() {
            return false;
        }
        let fresh = read_token(self.token_file.as_ref());
        let mut cached = lock(&self.file_token);
        let changed = *cached != fresh;
        *cached = fresh;
        changed
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.base_url)
    }

    /// One request; the body of a 2xx answer as text. Prefer the methods of `ServiceClient`.
    pub fn send(&self, method: Method, path: &str, body: Option<&Value>) -> ClientResult<String> {
        self.send_within(method, path, body, REQUEST_TIMEOUT)
    }

    /// [`Self::send`] with a time limit of its own, for the calls that work a long time.
    pub(super) fn send_within(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> ClientResult<String> {
        let result = self.send_once(method.clone(), path, body, limit);
        if result == Err(ClientError::Unauthorized) && self.reload_token() {
            return self.send_once(method, path, body, limit);
        }
        result
    }

    fn send_once(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> ClientResult<String> {
        self.check_door()?;
        let mut request = self
            .request(method, path)
            .timeout(limit)
            .bearer_auth(self.token());
        if let Some(body) = body {
            request = request.json(body);
        }
        self.runtime.block_on(async {
            let response = request.send().await.map_err(|e| self.unsent(&e))?;
            let status = response.status();
            let text = response
                .text()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))?;
            if status.is_success() {
                Ok(text)
            } else {
                Err(api::error_from(status.as_u16(), &text))
            }
        })
    }

    /// One request whatever its status: `(status, body)`. Transport errors and a refused token
    /// are still errors (the token is reloaded once, as in `send`).
    pub(super) fn send_raw(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> ClientResult<(u16, String)> {
        let result = self.send_raw_once(method.clone(), path, body);
        if result == Err(ClientError::Unauthorized) && self.reload_token() {
            return self.send_raw_once(method, path, body);
        }
        result
    }

    fn send_raw_once(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> ClientResult<(u16, String)> {
        self.check_door()?;
        let mut request = self.request(method, path).bearer_auth(self.token());
        if let Some(body) = body {
            request = request.json(body);
        }
        self.runtime.block_on(async {
            let response = request.send().await.map_err(|e| self.unsent(&e))?;
            let status = response.status().as_u16();
            let text = response
                .text()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))?;
            if status == 401 {
                return Err(ClientError::Unauthorized);
            }
            Ok((status, text))
        })
    }

    /// One request with a raw body (an image upload) whatever its status: `(status, body)`.
    /// Transport errors and a refused token are still errors (the token is reloaded once).
    pub(super) fn send_bytes(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> ClientResult<(u16, String)> {
        let once = || {
            self.check_door()?;
            let request = self
                .request(method.clone(), path)
                .bearer_auth(self.token())
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .body(bytes.to_vec());
            self.runtime.block_on(async {
                let response = request.send().await.map_err(|e| self.unsent(&e))?;
                let status = response.status().as_u16();
                let text = response
                    .text()
                    .await
                    .map_err(|e| ClientError::BadResponse(e.to_string()))?;
                if status == 401 {
                    return Err(ClientError::Unauthorized);
                }
                Ok((status, text))
            })
        };
        let result = once();
        if result == Err(ClientError::Unauthorized) && self.reload_token() {
            return once();
        }
        result
    }

    pub(super) fn get<T: DeserializeOwned>(&self, path: &str) -> ClientResult<T> {
        let text = self.send(Method::GET, path, None)?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    pub(super) fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> ClientResult<T> {
        let text = self.send(Method::POST, path, Some(body))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }
}

pub(super) fn mode_name(mode: WorkMode) -> &'static str {
    match mode {
        WorkMode::Worktree => "worktree",
        WorkMode::CurrentBranch => "current_branch",
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_token(file: Option<&PathBuf>) -> String {
    file.and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.trim().to_owned())
        .unwrap_or_default()
}

/// `GET` path of an image of a conversation.
fn attachment_path(source: &AttachmentSource, file: &str) -> String {
    match source {
        AttachmentSource::Execution(id) => {
            format!(
                "/executions/{}/attachments/{}",
                segment(id.as_str()),
                segment(file)
            )
        }
        AttachmentSource::Chat(id) => {
            format!(
                "/chats/{}/attachments/{}",
                segment(id.as_str()),
                segment(file)
            )
        }
        AttachmentSource::Task(_, task) => {
            format!(
                "/tasks/{}/attachments/{}",
                segment(task.as_str()),
                segment(file)
            )
        }
        AttachmentSource::Documents(task) => {
            format!(
                "/tasks/{}/pictures/{}",
                segment(task.as_str()),
                segment(file)
            )
        }
    }
}

/// Percent-encodes one path segment (ids are plain, names may hold anything).
pub(super) fn segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[cfg(test)]
use honeypot_core::ChatId;

#[cfg(test)]
mod tests;
