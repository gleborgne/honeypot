//! HTTP client of the local HoneyPot API.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, anyhow};
use honeypot_i18n::{t, translate};
use honeypot_store::DataLayout;
use reqwest::{Method, StatusCode};
use serde_json::Value;

pub struct Client {
    http: reqwest::Client,
    port: u16,
    token: String,
    token_path: PathBuf,
}

/// Looks `prefix.value` up in the translations; falls back to the raw value.
pub fn translate_or(prefix: &str, value: &str) -> String {
    let key = format!("{prefix}.{value}");
    let text = translate(&key, &[]);
    if text == key { value.to_owned() } else { text }
}

impl Client {
    pub fn new(layout: &DataLayout, port: u16) -> anyhow::Result<Self> {
        let token_path = layout.api_token_file();
        let token = std::fs::read_to_string(&token_path)
            .map(|t| t.trim().to_owned())
            .ok()
            .filter(|t| !t.is_empty())
            .ok_or_else(|| anyhow!(t!("cli.error.no_token", path = token_path.display())))?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .build()
            .context("http client")?;
        Ok(Self {
            http,
            port,
            token,
            token_path,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/api/v1{path}", self.port)
    }

    pub async fn get(&self, path: &str) -> anyhow::Result<Value> {
        self.request(Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> anyhow::Result<Value> {
        self.request(Method::POST, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> anyhow::Result<Value> {
        self.request(Method::DELETE, path, None).await
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> anyhow::Result<Value> {
        let mut request = self
            .http
            .request(method, self.url(path))
            .bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|e| {
            if e.is_connect() || e.is_timeout() {
                anyhow!(t!("cli.error.service_down", port = self.port))
            } else {
                anyhow!(t!("cli.error.bad_response", detail = e))
            }
        })?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(anyhow!(t!(
                "cli.error.unauthorized",
                path = self.token_path.display()
            )));
        }
        let text = response
            .text()
            .await
            .map_err(|e| anyhow!(t!("cli.error.bad_response", detail = e)))?;
        if status.is_success() {
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text)
                .map_err(|e| anyhow!(t!("cli.error.bad_response", detail = e)));
        }
        Err(api_error(&text, status))
    }
}

/// Translates the `{"error": {"code", "message"}}` body of the API by its code.
fn api_error(body: &str, status: StatusCode) -> anyhow::Error {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let error = parsed.as_ref().and_then(|v| v.get("error"));
    let code = error.and_then(|e| e.get("code")).and_then(Value::as_str);
    let message = error
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match code {
        Some(code) => {
            let key = format!("api.error.{code}");
            let text = translate(&key, &[]);
            if text == key {
                anyhow!("{message}")
            } else if message.is_empty() || code.starts_with("unknown_") {
                anyhow!(text)
            } else {
                anyhow!("{text} ({message})")
            }
        }
        None => anyhow!(t!("cli.error.bad_response", detail = status)),
    }
}
