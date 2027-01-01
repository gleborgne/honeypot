//! What the gateway refuses, on the mock data: every test is a way in that must stay closed.

use std::sync::Mutex;

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use honeypot_client::mock::MockClient;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

use super::*;

mod accounts;
mod agent_review;
mod agents;
mod conversations;
mod credential;
mod delivery;
mod late;
mod point_pictures;
mod points;
mod push;
mod questions;
mod review;
mod shelf;
mod team;
mod tries;

const LAN: &str = "192.168.1.20:7422";
const TAILNET: &str = "pc.example.ts.net:7443";

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<String>>>);

impl DeviceLog for Written {
    fn paired(&self, device: &MobileDevice) {
        let mut lines = self.0.lock().expect("lines");
        lines.push(format!("paired {}", device.name));
    }

    fn revoked(&self, device: &MobileDevice) {
        let mut lines = self.0.lock().expect("lines");
        lines.push(format!("revoked {}", device.name));
    }
}

struct Site {
    gateway: Gateway,
    /// The PC behind the gateway.
    client: Arc<MockClient>,
    written: Written,
    /// Keeps the doors open.
    stop: watch::Sender<bool>,
    lan: axum::Router,
    tailnet: axum::Router,
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// The status and the code of a refusal.
    fn refusal(&self) -> (u16, String) {
        let code = self.json()["error"]["code"].as_str().map(str::to_owned);
        (self.status.as_u16(), code.unwrap_or_default())
    }

    /// Both halves of what a phone just paired was given: `<cookie>|<key>`.
    fn pass(&self) -> String {
        let line = self.headers.get(header::SET_COOKIE).expect("a cookie");
        let line = line.to_str().expect("text");
        let cookie = line.split(';').next().expect("a pair");
        let body = self.json();
        format!("{cookie}|{}", body["key"].as_str().expect("a key"))
    }
}

fn refused(status: u16, code: &str) -> (u16, String) {
    (status, code.to_owned())
}

async fn send(door: &axum::Router, request: Request<Body>) -> Reply {
    let response = door.clone().oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.expect("a body");
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: body.to_vec(),
    }
}

/// `pass`: the cookie, then `|` and the key.
fn prove(request: axum::http::request::Builder, pass: &str) -> axum::http::request::Builder {
    let (cookie, key) = pass.split_once('|').unwrap_or((pass, ""));
    let request = request.header(header::COOKIE, cookie);
    if key.is_empty() {
        return request;
    }
    request.header("x-hp-key", key)
}

fn get(host: &str, path: &str, pass: &str) -> Request<Body> {
    let request = Request::get(path).header(header::HOST, host);
    prove(request, pass).body(Body::empty()).expect("request")
}

fn post(host: &str, path: &str, pass: &str, body: &Value) -> Request<Body> {
    let scheme = if host == TAILNET { "https" } else { "http" };
    let request = Request::post(path)
        .header(header::HOST, host)
        .header(header::ORIGIN, format!("{scheme}://{host}"))
        .header(header::CONTENT_TYPE, "application/json");
    prove(request, pass)
        .body(Body::from(body.to_string()))
        .expect("request")
}

fn without(mut request: Request<Body>, name: header::HeaderName) -> Request<Body> {
    request.headers_mut().remove(name);
    request
}

fn with(mut request: Request<Body>, name: header::HeaderName, value: &str) -> Request<Body> {
    let value = value.parse().expect("value");
    request.headers_mut().insert(name, value);
    request
}

const READS: [&str; 40] = [
    "/api/tries",
    "/api/push",
    "/api/session",
    "/api/attention",
    "/api/board",
    "/api/requests/req-perm",
    "/api/requests/req-diff/diff",
    "/api/requests/req-diff/review",
    "/api/requests/req-diff/review/diff/core",
    "/api/tasks/t-vague",
    "/api/tasks/t-vague/thread",
    "/api/tasks/t-vague/documents/plan-lots",
    "/api/tasks/t-vague/documents/audit-performance/versions/1",
    "/api/tasks/t-vague/documents/audit-performance/compare/1",
    "/api/tasks/t-vague/diff",
    "/api/new-task",
    "/api/accounts",
    "/api/projects",
    "/api/projects/honeypot",
    "/api/projects/honeypot/chats",
    "/api/projects/honeypot/memory",
    "/api/projects/honeypot/pulls",
    "/api/projects/honeypot/planned",
    "/api/chats/chat-quotas",
    "/api/images/task/t-azure/capture-1.png",
    "/api/images/execution/exec-t-azure/a.png",
    "/api/images/chat/chat-quotas/a.png",
    "/api/points",
    "/api/tasks/t-mails/points",
    "/api/tasks/t-mails/points/1",
    "/api/tasks/t-vague/private-points/private-1",
    "/api/tasks/t-vague/review",
    "/api/tasks/t-vague/review/entry",
    "/api/tasks/t-vague/review/code/1",
    "/api/tasks/t-vague/team",
    "/api/tasks/t-vague/team/requests/req-diff",
    "/api/tasks/t-vague/versions/shared-0",
    "/api/tasks/t-vague/plan",
    "/api/tasks/t-vague/logbook/e-1",
    "/api/tickets",
];
const WRITES: [&str; 75] = [
    "/api/tasks/t-csv/documents/resume/tries/t3/answer",
    "/api/push/key",
    "/api/push/on",
    "/api/push/off",
    "/api/tickets/search",
    "/api/tickets/import",
    "/api/tasks/t-vague/logbook/e-1",
    "/api/tasks/t-vague/logbook/e-1/redo",
    "/api/unpair",
    "/api/requests/req-perm/answer",
    "/api/requests/req-diff/review/draft",
    "/api/requests/req-diff/review/approve",
    "/api/requests/req-diff/review/corrections",
    "/api/tasks",
    "/api/tasks/t-vague/messages",
    "/api/tasks/t-vague/control",
    "/api/tasks/t-vague/snooze",
    "/api/tasks/t-vague/pin",
    "/api/tasks/t-vague/plan",
    "/api/tasks/t-vague/unplan",
    "/api/tasks/t-vague/waits",
    "/api/tasks/t-vague/reopen",
    "/api/tasks/t-vague/close",
    "/api/tasks/t-vague/start",
    "/api/tasks/t-vague/agents",
    "/api/tasks/t-vague/opened",
    "/api/tasks/t-vague/documents/audit-performance/explain/1",
    "/api/tasks/t-vague/documents/audit-performance/read/2",
    "/api/tasks/t-vague/documents/audit-performance/questions/q2/answer",
    "/api/tasks/t-vague/documents/audit-performance/react",
    "/api/tasks/t-vague/reactions/undo",
    "/api/story",
    "/api/visit/present",
    "/api/visit/seen",
    "/api/visit/undo",
    "/api/alerts/alert-azure-circles/hide",
    "/api/chats",
    "/api/chats/chat-quotas/messages",
    "/api/chats/chat-quotas/stop",
    "/api/chats/chat-quotas/requests/chat-perm-1/answer",
    "/api/tasks/t-mails/points",
    "/api/tasks/t-mails/points/undo",
    "/api/tasks/t-mails/points/band",
    "/api/tasks/t-mails/points/send",
    "/api/tasks/t-mails/points/task",
    "/api/tasks/t-mails/points/1/judge",
    "/api/tasks/t-mails/points/1/act",
    "/api/tasks/t-mails/points/1/edit",
    "/api/tasks/t-vague/private-points/private-1/share",
    "/api/tasks/t-vague/private-points/private-1/edit",
    "/api/tasks/t-vague/private-points/private-1/delete",
    "/api/tasks/t-vague/review",
    "/api/tasks/t-vague/review/stop",
    "/api/tasks/t-vague/review/remarks",
    "/api/tasks/t-vague/team",
    "/api/tasks/t-vague/team/agents/dev-2",
    "/api/tasks/t-vague/versions/req-perm",
    "/api/tasks/t-vague/agents/e/dev-1/engine",
    "/api/tasks/t-vague/agents/e/dev-1/name",
    "/api/tasks/t-vague/agents/e/dev-1/stop",
    "/api/tasks/t-vague/agents/e/dev-1/messages/m/edit",
    "/api/tasks/t-vague/agents/e/dev-1/messages/m/remove",
    "/api/tasks/t-vague/agents/e/dev-1/messages/m/now",
    "/api/tasks/t-vague/credit",
    "/api/tasks/t-vague/request",
    "/api/proposals/p/accept",
    "/api/proposals/p/dismiss",
    "/api/chats/chat-quotas/engine",
    "/api/chats/chat-quotas/credit",
    "/api/chats/chat-quotas/afresh",
    "/api/chats/chat-quotas/delete",
    "/api/chats/chat-quotas/messages/m/edit",
    "/api/chats/chat-quotas/messages/m/remove",
    "/api/chats/chat-quotas/messages/m/now",
    "/api/projects/honeypot/change",
];

impl Site {
    fn new() -> Self {
        Self::with(Devices::in_memory())
    }

    fn with(devices: Devices) -> Self {
        Self::on(devices, MockClient::new())
    }

    fn on(devices: Devices, client: MockClient) -> Self {
        let written = Written::default();
        let client = Arc::new(client);
        let gateway = Gateway::new(client.clone(), devices, Box::new(written.clone()), "test");
        let (stop, closing) = watch::channel(false);
        let door = Door::lan(LAN.parse().expect("address"));
        let lan = gateway.router(door, closing.clone());
        let tailnet = gateway.router(Door::tailscale(TAILNET), closing);
        Self {
            gateway,
            client,
            written,
            stop,
            lan,
            tailnet,
        }
    }

    fn code(&self, channel: MobileChannel) -> String {
        self.gateway
            .open_pairing(channel, "")
            .expect("a window")
            .code
    }

    /// The pass of a phone just paired on the local network.
    async fn phone(&self, name: &str) -> String {
        let code = self.code(MobileChannel::Lan);
        let body = json!({ "code": code, "name": name });
        let reply = send(&self.lan, post(LAN, "/api/pair", "", &body)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
        reply.pass()
    }

    async fn read(&self, path: &str, cookie: &str) -> Reply {
        send(&self.lan, get(LAN, path, cookie)).await
    }

    async fn write(&self, path: &str, cookie: &str, body: Value) -> Reply {
        send(&self.lan, post(LAN, path, cookie, &body)).await
    }
}

#[tokio::test]
async fn another_host_or_origin_gets_nothing_even_with_the_cookie() {
    let site = Site::new();
    let cookie = site.phone("Phone").await;
    let read = || get(LAN, "/api/board", &cookie);
    let message = json!({ "key": "k", "text": "hello", "images": [] });
    let write = || post(LAN, "/api/tasks/t-vague/messages", &cookie, &message);
    assert_eq!(send(&site.lan, read()).await.status, StatusCode::OK);

    let bad_host = refused(403, "bad_host");
    for host in ["evil.example", "127.0.0.1:7422", "192.168.1.20", TAILNET] {
        let request = with(read(), header::HOST, host);
        assert_eq!(send(&site.lan, request).await.refusal(), bad_host, "{host}");
    }
    let request = without(read(), header::HOST);
    assert_eq!(send(&site.lan, request).await.refusal(), bad_host);
    let mut twice = read();
    let other = "evil.example".parse().expect("value");
    twice.headers_mut().append(header::HOST, other);
    assert_eq!(send(&site.lan, twice).await.refusal(), bad_host);

    let bad_origin = refused(403, "bad_origin");
    for origin in ["http://evil.example", "https://192.168.1.20:7422", "null"] {
        let request = with(read(), header::ORIGIN, origin);
        assert_eq!(send(&site.lan, request).await.refusal(), bad_origin);
        let request = with(write(), header::ORIGIN, origin);
        assert_eq!(send(&site.lan, request).await.refusal(), bad_origin);
    }
    let request = without(write(), header::ORIGIN);
    assert_eq!(send(&site.lan, request).await.refusal(), bad_origin);
    // The page itself is not served to another name either (DNS rebinding).
    let page = send(&site.lan, get("evil.example", "/", "")).await;
    assert_eq!(page.status, StatusCode::FORBIDDEN);

    for kind in ["text/plain", "application/x-www-form-urlencoded"] {
        let request = with(write(), header::CONTENT_TYPE, kind);
        let refusal = send(&site.lan, request).await.refusal();
        assert_eq!(refusal, refused(400, "not_json"), "{kind}");
    }
    let request = without(write(), header::CONTENT_TYPE);
    let refusal = send(&site.lan, request).await.refusal();
    assert_eq!(refusal, refused(400, "not_json"));
}

#[tokio::test]
async fn every_route_of_data_needs_a_paired_phone() {
    let site = Site::new();
    let not_paired = refused(401, "not_paired");
    for path in READS {
        for cookie in ["", "hp=", "hp=wrong", "other=1"] {
            let refusal = site.read(path, cookie).await.refusal();
            assert_eq!(refusal, not_paired, "{path} {cookie}");
        }
    }
    for path in WRITES {
        let refusal = site.write(path, "", json!({})).await.refusal();
        assert_eq!(refusal, not_paired, "{path}");
    }
    let events = with(
        get(LAN, "/api/events", ""),
        header::ORIGIN,
        &format!("http://{LAN}"),
    );
    assert_eq!(send(&site.lan, events).await.refusal(), not_paired);
}

#[tokio::test]
async fn a_phone_only_works_on_the_channel_it_was_paired_on() {
    let site = Site::new();
    let lan = site.phone("Lan").await;
    let token = lan.split_once('=').expect("a pair").1.to_owned();
    // Its token, under the name the other door reads.
    let request = get(TAILNET, "/api/board", &format!("__Host-hp={token}"));
    let refusal = send(&site.tailnet, request).await.refusal();
    assert_eq!(refusal, refused(401, "not_paired"));

    // The code of one channel does not open the other, and still works on its own.
    let body = json!({ "code": site.code(MobileChannel::Tailscale), "name": "Away" });
    let wrong_door = site.write("/api/pair", "", body.clone()).await;
    assert_eq!(wrong_door.refusal(), refused(403, "pairing_closed"));
    let paired = send(&site.tailnet, post(TAILNET, "/api/pair", "", &body)).await;
    assert_eq!(paired.status, StatusCode::OK);
    assert_eq!(paired.json()["session"]["secure"], json!(true));
    let line = paired.headers[header::SET_COOKIE].to_str().expect("text");
    for part in ["__Host-hp=", "Secure", "HttpOnly", "SameSite=Strict"] {
        assert!(line.contains(part), "{line}");
    }
    let mine = get(TAILNET, "/api/board", &paired.pass());
    assert_eq!(send(&site.tailnet, mine).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_code_works_once_and_dies_after_five_wrong_tries() {
    let site = Site::new();
    let pair = |code: &str| site.write("/api/pair", "", json!({ "code": code, "name": "P" }));
    let closed = refused(403, "pairing_closed");
    assert_eq!(pair("123456").await.refusal(), closed);

    let code = site.code(MobileChannel::Lan);
    assert_eq!(pair(&code).await.status, StatusCode::OK);
    assert_eq!(pair(&code).await.refusal(), closed);

    let code = site.code(MobileChannel::Lan);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..4 {
        assert_eq!(pair(wrong).await.refusal(), refused(403, "bad_code"));
    }
    assert_eq!(pair(wrong).await.refusal(), closed);
    assert_eq!(pair(&code).await.refusal(), closed);
    // A new window does not start the count of the minute again.
    let code = site.code(MobileChannel::Lan);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..5 {
        pair(wrong).await;
    }
    let code = site.code(MobileChannel::Lan);
    assert_eq!(pair(&code).await.refusal(), refused(429, "too_many_tries"));
    assert_eq!(site.gateway.devices().len(), 1);
}

#[tokio::test]
async fn unchanged_views_reuse_only_authorized_answers() {
    let site = Site::new();
    let cookie = site.phone("Reader").await;
    let first = site.read("/api/tasks/t-vague", &cookie).await;
    let tag = first.headers[header::ETAG].to_str().unwrap();
    let request = |pass| {
        with(
            get(LAN, "/api/tasks/t-vague", pass),
            header::IF_NONE_MATCH,
            tag,
        )
    };
    let same = send(&site.lan, request(&cookie)).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    assert!(same.body.is_empty());
    assert_eq!(
        send(&site.lan, request("")).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_revoked_phone_is_out_and_the_others_stay() {
    let site = Site::new();
    let (lost, kept) = (site.phone("Lost").await, site.phone("Kept").await);
    let devices = site.gateway.devices();
    let id = &devices.iter().find(|d| d.name == "Lost").expect("lost").id;
    assert!(site.gateway.revoke(id).expect("written"));
    assert!(!site.gateway.revoke(id).expect("nothing to write"));
    assert_eq!(
        site.read("/api/attention", &lost).await.refusal(),
        refused(401, "not_paired")
    );
    let board = site.read("/api/board", &kept).await.json();
    let attention = site.read("/api/attention", &kept).await.json();
    assert_eq!(
        attention,
        json!({
            "requests": board["requests"].as_array().unwrap().len(),
            "chats": board["chats_waiting"],
        })
    );
    assert_eq!(site.read("/api/attention", &kept).await.json(), attention);
    let refusal = site.read("/api/board", &lost).await.refusal();
    assert_eq!(refusal, refused(401, "not_paired"));
    assert_eq!(site.read("/api/board", &kept).await.status, StatusCode::OK);

    let out = site.write("/api/unpair", &kept, json!({})).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    // Late, it would erase the cookie of a tab that paired again meanwhile.
    assert!(!out.headers.contains_key(header::SET_COOKIE));
    let refusal = site.read("/api/board", &kept).await.refusal();
    assert_eq!(refusal, refused(401, "not_paired"));
    let written = site.written.0.lock().expect("lines").clone();
    assert_eq!(
        written,
        ["paired Lost", "paired Kept", "revoked Lost", "revoked Kept"]
    );
}

#[tokio::test]
async fn what_cannot_be_undone_needs_a_yes_and_is_answered_once() {
    let site = Site::new();
    let (one, two) = (site.phone("One").await, site.phone("Two").await);
    let path = "/api/requests/req-diff/answer";
    let refusal = site.write(path, &one, json!({ "kind": "approve" })).await;
    assert_eq!(refusal.refusal(), refused(409, "confirmation_required"));
    let not_offered = site.write(path, &one, json!({ "kind": "allow" })).await;
    assert_eq!(not_offered.refusal(), refused(400, "not_a_choice"));

    let yes = json!({ "kind": "approve", "confirmed": true });
    let done = site.write(path, &one, yes.clone()).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    let late = site.write(path, &two, yes).await;
    assert_eq!(late.refusal(), refused(409, "already_answered"));
    let sentence = late.json()["error"]["answered"]["sentence"].to_string();
    assert!(sentence.contains("One"), "{sentence}");
}

#[tokio::test]
async fn what_ends_a_run_for_good_needs_a_yes() {
    let site = Site::new();
    let phone = site.phone("One").await;
    let shown = site.read("/api/requests/req-failure", &phone).await.json();
    let choices = shown["choices"].as_array().expect("choices").clone();
    let abort = choices.iter().find(|c| c["kind"] == "abort");
    assert!(abort.expect("offered")["confirm"]["button"].is_string());
    let run = site.read("/api/tasks/t-vague", &phone).await.json()["execution"].clone();
    let control = "/api/tasks/t-vague/control";
    let another = json!({ "action": "cancel", "execution": "another", "confirmed": true });
    let refusal = site.write(control, &phone, another).await.refusal();
    assert_eq!(refusal, refused(409, "state_changed"));
    for (path, body) in [
        (
            "/api/requests/req-failure/answer",
            json!({ "kind": "abort" }),
        ),
        (control, json!({ "action": "cancel", "execution": run })),
    ] {
        let refusal = site.write(path, &phone, body.clone()).await.refusal();
        assert_eq!(refusal, refused(409, "confirmation_required"), "{path}");
        let mut yes = body;
        yes["confirmed"] = json!(true);
        let done = site.write(path, &phone, yes).await;
        assert_eq!(done.status, StatusCode::NO_CONTENT, "{path}");
    }
}

#[tokio::test]
async fn a_task_whose_run_is_over_is_closed_after_a_yes() {
    let site = Site::new();
    let phone = site.phone("One").await;
    let page = "/api/tasks/t-vague";
    let control = "/api/tasks/t-vague/control";
    let task = site.read(page, &phone).await.json();
    assert_eq!(task["can_close"], false);
    let run = task["execution"].clone();
    let body =
        |action: &str, yes: bool| json!({ "action": action, "execution": run, "confirmed": yes });
    let early = site.write(control, &phone, body("close", true)).await;
    assert_eq!(early.refusal(), refused(409, "state_changed"));

    let over = site.write(control, &phone, body("cancel", true)).await;
    assert_eq!(over.status, StatusCode::NO_CONTENT);
    assert_eq!(site.read(page, &phone).await.json()["can_close"], true);
    let unasked = site.write(control, &phone, body("close", false)).await;
    assert_eq!(unasked.refusal(), refused(409, "confirmation_required"));
    let done = site.write(control, &phone, body("close", true)).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    assert_eq!(site.read(page, &phone).await.json()["can_close"], false);
}

#[tokio::test]
async fn a_task_still_going_is_ended_and_closed_at_once() {
    let site = Site::new();
    let phone = site.phone("One").await;
    let page = "/api/tasks/t-vague";
    let control = "/api/tasks/t-vague/control";
    let task = site.read(page, &phone).await.json();
    assert_eq!(task["can_end_and_close"], true);
    let mut body = json!({ "action": "end_and_close", "execution": task["execution"] });
    let unasked = site.write(control, &phone, body.clone()).await;
    assert_eq!(unasked.refusal(), refused(409, "confirmation_required"));
    body["confirmed"] = json!(true);
    let done = site.write(control, &phone, body).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    let closed = honeypot_client::ServiceClient::closed_tasks(&*site.client).expect("closed");
    assert!(closed.iter().any(|task| task.id.as_str() == "t-vague"));
    let task = site.read(page, &phone).await.json();
    assert_eq!(task["can_end_and_close"], false);
}

#[tokio::test]
async fn a_task_is_deleted_for_what_was_shown_only() {
    let site = Site::new();
    let phone = site.phone("One").await;
    let page = "/api/tasks/t-vague";
    let delete = "/api/tasks/t-vague/delete";
    let shown = site
        .read("/api/tasks/t-vague/deletion", &phone)
        .await
        .json();
    assert_eq!(shown["running"], true);
    assert_eq!(shown["lost"].as_array().expect("lost").len(), 3);
    // As if its agents had started after the list was read.
    let behind = json!({ "token": shown["token"], "running": false });
    let refusal = site.write(delete, &phone, behind).await.refusal();
    assert_eq!(refusal, refused(409, "deletion_unconfirmed"));
    assert_eq!(site.read(page, &phone).await.status, StatusCode::OK);

    let seen = json!({ "token": shown["token"], "running": true });
    let done = site.write(delete, &phone, seen).await;
    assert_eq!(done.json(), json!({ "warning": null }));
    let gone = site.read(page, &phone).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_same_key_sends_one_message() {
    let site = Site::new();
    let cookie = site.phone("Phone").await;
    let path = "/api/tasks/t-vague/messages";
    let body = json!({ "key": "once", "text": "only one of me", "images": [] });
    for _ in 0..2 {
        let reply = site.write(path, &cookie, body.clone()).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }
    let thread = site.read("/api/tasks/t-vague/thread", &cookie).await;
    let text = thread.json().to_string();
    assert_eq!(text.matches("only one of me").count(), 1);

    let body = json!({ "key": "new", "text": "One task", "project": "honeypot" });
    let first = site.write("/api/tasks", &cookie, body.clone()).await.json();
    let again = site.write("/api/tasks", &cookie, body).await.json();
    assert!(first["id"].is_string());
    assert_eq!(first, again);
}

#[tokio::test]
async fn names_never_leave_their_folder_and_unknown_routes_say_nothing() {
    let site = Site::new();
    let cookie = site.phone("Phone").await;
    for path in [
        "/api/tasks/t-vague/documents/..%2F..%2Fphones.json",
        "/api/tasks/t-vague/documents/..%5C..%5Cphones.json",
        "/api/tasks/..%2F..%2Fx",
        "/api/images/task/t-azure/..%2Fapi.token",
        "/api/images/execution/..%2F..%2Fglobal/api.token",
        "/api/images/chat/chat-quotas/C:%5Cx.png",
        "/api/images/chat/chat-quotas/a%00.png",
        "/assets/..%2F..%2FCargo.toml",
        "/assets/../../Cargo.toml",
        "/..%5CCargo.toml",
        "/api/v1/health",
        "/api/v1/mobile",
        "/api/v1/board",
        "/api/nothing",
        "/api",
        "/index.php",
    ] {
        let reply = site.read(path, &cookie).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
    for method in [
        Method::PUT,
        Method::DELETE,
        Method::PATCH,
        Method::OPTIONS,
        Method::TRACE,
    ] {
        let mut request = post(LAN, "/api/board", &cookie, &json!({}));
        *request.method_mut() = method.clone();
        let reply = send(&site.lan, request).await;
        assert!(reply.status.is_client_error(), "{method}");
        let cors = reply.headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN);
        assert!(cors.is_none(), "{method}");
    }
}

#[tokio::test]
async fn a_body_has_a_size_and_only_known_fields() {
    let site = Site::new();
    let cookie = site.phone("Phone").await;
    let long = json!({ "kind": "reply", "text": "x".repeat(70 * 1024) });
    let reply = site
        .write("/api/requests/req-question/answer", &cookie, long)
        .await;
    assert_eq!(reply.refusal(), refused(413, "too_large"));
    let always = json!({ "kind": "allow", "always": true });
    let reply = site
        .write("/api/requests/req-perm/answer", &cookie, always)
        .await;
    assert_eq!(reply.refusal(), refused(400, "bad_request"));
    let script = json!({ "name": "a.png", "media_type": "image/png", "data": "PHNjcmlwdD4=" });
    let body = json!({ "key": "k", "text": "", "images": [script] });
    let reply = site
        .write("/api/tasks/t-vague/messages", &cookie, body)
        .await;
    assert_eq!(reply.refusal(), refused(400, "bad_image"));
}

#[tokio::test]
async fn every_answer_carries_the_safety_headers() {
    let site = Site::new();
    let cookie = site.phone("Phone").await;
    let elsewhere = send(&site.lan, get("evil.example", "/", "")).await;
    for reply in [
        site.read("/", "").await,
        site.read("/theme.css", "").await,
        site.read("/api/board", &cookie).await,
        site.read("/api/board", "").await,
        site.read("/nothing", "").await,
        elsewhere,
    ] {
        let value = |name: &str| reply.headers[name].to_str().expect("text").to_owned();
        assert!(value("content-security-policy").starts_with("default-src 'none'"));
        assert!(!value("content-security-policy").contains("unsafe"));
        assert!(value("content-security-policy").contains("img-src 'self' blob:;"));
        assert_eq!(value("x-content-type-options"), "nosniff");
        assert_eq!(value("x-frame-options"), "DENY");
        assert_eq!(value("referrer-policy"), "no-referrer");
    }
    let board = site.read("/api/board", &cookie).await;
    assert_eq!(board.headers[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn a_revoked_phone_loses_its_live_connection_at_once() {
    let site = Site::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("address");
    let door = Door::lan(address);
    let origin = door.url().to_owned();
    let listening = site.gateway.listen(listener, door).expect("listening");
    let pass = site.phone("Phone").await;

    let request = |origin: &str, pass: &str| {
        let (cookie, key) = pass.split_once('|').expect("two halves");
        let protocols = format!("hp, key.{key}");
        let mut request = format!("ws://{address}/api/events")
            .into_client_request()
            .expect("request");
        let headers = request.headers_mut();
        headers.insert(header::ORIGIN, origin.parse().expect("origin"));
        headers.insert(header::COOKIE, cookie.parse().expect("cookie"));
        let protocols = protocols.parse().expect("protocols");
        headers.insert(header::SEC_WEBSOCKET_PROTOCOL, protocols);
        request
    };
    for (origin, pass) in [
        ("http://evil.example", pass.as_str()),
        (&origin, "hp=no|no"),
    ] {
        let refused = tokio_tungstenite::connect_async(request(origin, pass)).await;
        assert!(refused.is_err(), "{origin} {pass}");
    }

    let open = async || {
        let connected = tokio_tungstenite::connect_async(request(&origin, &pass)).await;
        let (mut socket, answer) = connected.expect("connected");
        assert_eq!(answer.headers()[header::SEC_WEBSOCKET_PROTOCOL], "hp");
        let first = socket.next().await.expect("a message").expect("text");
        assert!(first.to_text().expect("text").contains("ping"));
        socket
    };
    let mut socket = open().await;
    // What a phone says there means nothing.
    socket.send(Message::text("{}")).await.expect("sent");
    let id = site.gateway.devices()[0].id.clone();
    site.gateway.revoke(&id).expect("written");
    let said = tokio::time::timeout(Duration::from_secs(5), async {
        let mut said = Vec::new();
        while let Some(Ok(message)) = socket.next().await {
            said.push(message.to_string());
        }
        said
    });
    let said = said.await.expect("closed at once");
    assert!(said.iter().any(|m| m.contains("revoked")), "{said:?}");

    listening.stop().await;
    assert!(TcpListener::bind(address).await.is_ok(), "the port is free");
}
