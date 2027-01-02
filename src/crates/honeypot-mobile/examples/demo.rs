//! The gateway on the mock data of the app, for whoever works on the page:
//! `cargo run -p honeypot-mobile --example demo`. A case of the review may follow:
//! `-- review-hand-edits`, `review-held`, `review-unreadable`, `review-moving`…, or for the guided
//! review `review-guide`, `-redo`, `-corrections`, `-approve`, `-mixed`, `-no-points`, `-again`,
//! `-gone`. For the review by an agent: `agent-review-ask`, `-running`, `-done`, `-failed`,
//! `-nothing`, `-handled`, `-fallback`. For a team: `team-proposal`, `team`, `team-failed`,
//! `team-supervisor`, `team-versions`, `team-alone`, `team-over`, `team-none`. `HONEYPOT_DEMO_PORT` takes another port than 7431.
//! `HONEYPOT_DEMO_SERVICE` and `HONEYPOT_DEMO_TOKEN` show a real service instead, for example the
//! `puppets` of `honeypot-service`.
//!
//! Two shortcuts live here and nowhere else, in a layer in front of the real routes: the code
//! [`CODE`] always opens a window of its own, and the page may come from Vite's dev server.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use anyhow::Context as _;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_LENGTH, ORIGIN};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use honeypot_client::RemoteClient;
use honeypot_client::http::{HttpClient, ServiceAddress};
use honeypot_client::mock::{MockAgentReview, MockClient, MockGuide, MockReview, MockTeam};
use honeypot_core::mobile::{MobileChannel, MobileDevice};
use honeypot_gate::{DeviceLog, Door};
use honeypot_mobile::devices::Devices;
use honeypot_mobile::gateway::Gateway;
use serde_json::Value;
use tokio::net::TcpListener;

const PORT: u16 = 7431;
const CODE: &str = "123456";
const DEV_SERVER: &str = "http://localhost:5173";

struct Printed;

impl DeviceLog for Printed {
    fn paired(&self, device: &MobileDevice) {
        println!("paired: {}", device.name);
    }

    fn revoked(&self, device: &MobileDevice) {
        println!("revoked: {}", device.name);
    }
}

#[derive(Clone)]
struct Shortcuts {
    gateway: Gateway,
    origin: HeaderValue,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let port = match std::env::var("HONEYPOT_DEMO_PORT") {
        Ok(port) => port.parse().context("HONEYPOT_DEMO_PORT")?,
        Err(_) => PORT,
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let door = Door::lan(address);
    let url = door.url().to_owned();
    let mut client = MockClient::new();
    if let Some(name) = std::env::args().nth(1) {
        client = if name == "stands" {
            client.with_request_stands()
        } else if let Some(case) = MockGuide::of_screen(&name) {
            client.with_guide(case)
        } else if let Some(case) = MockAgentReview::of_screen(&name) {
            client.with_agent_review(case)
        } else if let Some(case) = MockTeam::of_screen(&name) {
            client.with_team(case)
        } else {
            let case = MockReview::of_screen(&name);
            client.with_review(case.with_context(|| format!("unknown case: {name}"))?)
        };
    }
    let client: Arc<dyn RemoteClient> = match std::env::var("HONEYPOT_DEMO_SERVICE") {
        Ok(base_url) => Arc::new(HttpClient::new(ServiceAddress {
            base_url,
            token: std::env::var("HONEYPOT_DEMO_TOKEN").ok(),
            token_file: None,
        })),
        Err(_) => Arc::new(client),
    };
    let gateway = Gateway::new(client, Devices::in_memory(), Box::new(Printed), "demo");
    let shortcuts = Shortcuts {
        gateway: gateway.clone(),
        origin: HeaderValue::from_str(&url)?,
    };
    let listener = TcpListener::bind(address).await?;
    let listening = gateway.listen_with(listener, door, |routes| {
        Router::new()
            .fallback_service(routes)
            .layer(middleware::from_fn_with_state(shortcuts, shorten))
    })?;
    println!("{url}  code: {CODE}  (dev server: {DEV_SERVER})");
    tokio::signal::ctrl_c().await?;
    listening.stop().await;
    Ok(())
}

async fn shorten(State(demo): State<Shortcuts>, mut request: Request, next: Next) -> Response {
    let headers = request.headers_mut();
    if headers.get(ORIGIN).is_some_and(|o| o == DEV_SERVER) {
        headers.insert(ORIGIN, demo.origin.clone());
    }
    if request.uri().path() != "/api/pair" {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, 64 * 1024).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let body = open_window(&demo.gateway, &bytes).unwrap_or_else(|| bytes.to_vec());
    parts.headers.remove(CONTENT_LENGTH);
    next.run(Request::from_parts(parts, Body::from(body))).await
}

/// The same body with the code of a window opened for it; `None` for any other code.
fn open_window(gateway: &Gateway, body: &[u8]) -> Option<Vec<u8>> {
    let mut body: Value = serde_json::from_slice(body).ok()?;
    let code = body.get_mut("code")?;
    if code.as_str()?.replace(' ', "") != CODE {
        return None;
    }
    let window = gateway.open_pairing(MobileChannel::Lan, "").ok()?;
    *code = Value::from(window.code);
    serde_json::to_vec(&body).ok()
}
