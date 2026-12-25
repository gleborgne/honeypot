//! A whole service whose agents are played by hand, to drive the app against a real service
//! without a model: `cargo run -p honeypot-service --example puppets`.
//!
//! `HONEYPOT_PORT`, `HONEYPOT_DATA_DIR`, `HONEYPOT_ROOT` and `HONEYPOT_PUPPETS_PORT` are required
//! (never those of the person's own service). Only `harness: fake` agents start: no other harness
//! is registered, and no account of the machine is read.
//!
//! On `127.0.0.1:$HONEYPOT_PUPPETS_PORT`:
//! - `GET /`: the sessions, in the order they opened, with what each was told;
//! - `POST /` `{"agent":"dev","tool":"publish_document","arguments":{…}}`: the last session of
//!   `dev` calls a tool of HoneyPot, as a real agent does;
//! - `POST /` `{"agent":"dev","event":{"type":"message","text":"…"}}`: its harness says so (any
//!   `HarnessEvent`; `turn_completed` ends the turn).

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Context as _;
use async_trait::async_trait;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use honeypot_core::HarnessKind;
use honeypot_engine::{ENV_AGENT, ENV_MCP_URL, ENV_ROLE, HarnessRegistry};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, PermissionDecision, SessionSpec,
    UserMessage,
};
use honeypot_service::{HarnessSetup, Service, ServiceConfig};
use honeypot_store::DataLayout;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// `honeypot_mcp::TOKEN_ENV_VAR` (the service does not depend on the MCP crate).
const TOKEN_ENV_VAR: &str = "HONEYPOT_MCP_TOKEN";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    honeypot_i18n::init_from_env();
    let layout = DataLayout::new(PathBuf::from(required("HONEYPOT_DATA_DIR")?));
    let mut config = ServiceConfig::new(layout, PathBuf::from(required("HONEYPOT_ROOT")?));
    config.addr = local(&required("HONEYPOT_PORT")?)?;
    config.sign_in.logins.clear();
    let puppets = Puppets::default();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);

    let control = local(&required("HONEYPOT_PUPPETS_PORT")?)?;
    let listener = tokio::net::TcpListener::bind(control).await?;
    let routes = Router::new()
        .route("/", get(sessions).post(play))
        .with_state(puppets);
    println!("service: http://{}  agents: http://{control}", config.addr);
    tokio::select! {
        ended = Service::run(config) => ended,
        ended = async { axum::serve(listener, routes).await } => Ok(ended?),
    }
}

fn required(name: &str) -> anyhow::Result<String> {
    std::env::var(name).with_context(|| format!("{name} is required"))
}

fn local(port: &str) -> anyhow::Result<SocketAddr> {
    let port: u16 = port.trim().parse().context("a port")?;
    anyhow::ensure!(port != 7420, "7420 is the port of the person's own service");
    Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

/// One agent session.
#[derive(Clone)]
struct Puppet {
    agent: String,
    role: String,
    url: Option<String>,
    token: Option<String>,
    told: Arc<Mutex<Vec<String>>>,
    events: mpsc::UnboundedSender<HarnessEvent>,
}

#[derive(Clone, Default)]
struct Puppets {
    started: Arc<Mutex<Vec<Puppet>>>,
    http: reqwest::Client,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn sessions(State(puppets): State<Puppets>) -> Json<Value> {
    let started = lock(&puppets.started).clone();
    let told = |p: &Puppet| json!({ "agent": p.agent, "role": p.role, "open": !p.events.is_closed(), "told": *lock(&p.told) });
    Json(started.iter().map(told).collect())
}

/// What the last session of an agent does.
#[derive(Deserialize)]
struct Act {
    agent: String,
    #[serde(flatten)]
    what: What,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum What {
    Tool {
        tool: String,
        #[serde(default)]
        arguments: Value,
    },
    Event {
        event: HarnessEvent,
    },
}

async fn play(State(puppets): State<Puppets>, Json(act): Json<Act>) -> (StatusCode, String) {
    let puppet = {
        let started = lock(&puppets.started);
        let mut open = started.iter().rev().filter(|p| !p.events.is_closed());
        open.find(|p| p.agent == act.agent).cloned()
    };
    let Some(puppet) = puppet else {
        let text = format!("no open session of {}", act.agent);
        return (StatusCode::NOT_FOUND, text);
    };
    match act.what {
        What::Event { event } => match puppet.events.send(event) {
            Ok(()) => (StatusCode::OK, String::new()),
            Err(error) => (StatusCode::GONE, error.to_string()),
        },
        What::Tool { tool, arguments } => {
            match call(&puppets.http, &puppet, &tool, &arguments).await {
                Ok(text) => (StatusCode::OK, text),
                Err(error) => (StatusCode::BAD_GATEWAY, format!("{error:#}")),
            }
        }
    }
}

/// `tools/call` on the MCP server of the engine, with the token of the session.
async fn call(
    http: &reqwest::Client,
    puppet: &Puppet,
    tool: &str,
    arguments: &Value,
) -> anyhow::Result<String> {
    let url = puppet.url.as_ref().context("this session has no tool")?;
    let call = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments }
    });
    let mut request = http.post(url).json(&call);
    if let Some(token) = &puppet.token {
        request = request.bearer_auth(token);
    }
    Ok(request.send().await?.text().await?)
}

/// Registered *not bridged*: the sessions reach the tools over MCP.
#[async_trait]
impl Harness for Puppets {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let env = |name: &str| spec.env.get(name).cloned();
        let (events, rx) = mpsc::unbounded_channel();
        let role = env(ENV_ROLE).unwrap_or_default();
        let puppet = Puppet {
            agent: env(ENV_AGENT).unwrap_or_else(|| role.clone()),
            role,
            url: env(ENV_MCP_URL),
            token: env(TOKEN_ENV_VAR),
            told: Arc::default(),
            events,
        };
        let id = match spec.resume {
            Some(id) => id,
            None => format!("puppet-{}", lock(&self.started).len()),
        };
        let _ = puppet
            .events
            .send(HarnessEvent::SessionStarted { session_id: id });
        lock(&self.started).push(puppet.clone());
        Ok(Box::new(PuppetSession { puppet, rx }))
    }
}

struct PuppetSession {
    puppet: Puppet,
    rx: mpsc::UnboundedReceiver<HarnessEvent>,
}

#[async_trait]
impl HarnessSession for PuppetSession {
    fn session_id(&self) -> Option<&str> {
        None
    }

    fn accepts_images(&self) -> bool {
        true
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let images = message.images.len();
        let mut told = message.text;
        if images > 0 {
            told.push_str(&format!("\n[{images} image(s)]"));
        }
        lock(&self.puppet.told).push(told);
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        self.rx.recv().await
    }

    async fn answer_permission(
        &mut self,
        _request_id: &str,
        _decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        Ok(())
    }

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        let _ = self
            .puppet
            .events
            .send(HarnessEvent::TurnStopped { unread: 0 });
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        self.rx.close();
        Ok(())
    }
}
