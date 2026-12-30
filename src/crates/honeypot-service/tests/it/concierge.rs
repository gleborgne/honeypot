//! The concierge's daily digest (spec §17), end to end through the API: its agent file, its
//! settings, a digest on demand or caught up at start, its refusals, and its tools over MCP.
//! The clock is fixed and the time zone is UTC, so nothing is due unless a test says so.

use std::sync::{Arc, Mutex};

use crate::common::*;
use async_trait::async_trait;
use futures_util::StreamExt;
use honeypot_core::HarnessKind;
use honeypot_engine::{ENV_MCP_URL, HarnessRegistry};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, PermissionDecision, SessionSpec,
    UserMessage,
};
use honeypot_service::{Clock, HarnessSetup, ServiceConfig};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const CONCIERGE: &str = "# My concierge, kept across edits.\nname: concierge\nharness: fake\ntools:\n  allow: []\ninstructions: Write the digest.\n";

/// The concierge reads the overview, keeps a note, publishes; its permission request is
/// denied on the way.
const DIGEST_SCRIPT: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "ls" } }
      - { type: tool_call, id: t1, name: overview, input: {} }
      - { type: tool_call, id: t2, name: notebook_write, input: { content: "seen at 05:00" } }
      - { type: tool_call, id: t3, name: post_note, input: { kind: digest, text: "Nothing urgent." } }
"#;

/// A concierge that forgets to publish.
const SILENT_SCRIPT: &str = r#"
turns:
  - events:
      - { type: message, text: "I looked around." }
"#;

fn at(ts: &str) -> Clock {
    let now: Timestamp = ts.parse().unwrap();
    Clock::new(move || now)
}

/// The service config at a fixed time (05:00 UTC: before the 09:00 digest).
fn config(env: &Env, script: &str, now: &str) -> ServiceConfig {
    let mut config = env.config_with_script(script);
    config.clock = at(now);
    config.time_zone = TimeZone::UTC;
    config
}

fn with_concierge(env: &Env) {
    std::fs::write(env.root.join("agents/concierge.yaml"), CONCIERGE).unwrap();
}

async fn wait_for_digest(service: &Running) -> Value {
    wait_for("a digest", || async {
        let view = service.get("/concierge").await;
        (!view["last_digest"].is_null() && view["status"] != "running").then_some(view)
    })
    .await
}

async fn digest(service: &Running) -> (StatusCode, Value) {
    service
        .call(Method::POST, "/concierge/digest", Some(json!({})))
        .await
}

async fn put_settings(service: &Running, f: impl FnOnce(&mut Value)) -> (StatusCode, Value) {
    let mut settings = service.get("/settings").await["settings"].clone();
    f(&mut settings);
    service.call(Method::PUT, "/settings", Some(settings)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_digest_on_demand_is_published_and_nothing_else_shows() {
    let env = Env::no_repo();
    with_concierge(&env);
    let service = Running::start(config(&env, DIGEST_SCRIPT, "2026-06-01T05:00:00Z"));

    let view = service.get("/concierge").await;
    assert_eq!(view["enabled"], true, "{view}");
    assert_eq!(view["agent_exists"], true);
    assert_eq!(view["agent"]["harness"], "fake");
    assert_eq!(view["agent_error"], Value::Null);
    assert_eq!(view["status"], "idle");
    assert_eq!(view["wakeups_today"], 0);
    assert_eq!(view["max_wakeups_per_day"], 20);
    assert_eq!(view["next_digest_at"], "2026-06-01T09:00:00Z");
    assert_eq!(view["last_digest"], Value::Null);

    let url = format!(
        "ws://{}/api/v1/events?token={}",
        service.addr, service.token
    );
    let (mut socket, _) = connect_async(url).await.unwrap();

    let (status, body) = digest(&service).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body, json!({ "status": "running" }));

    let view = wait_for_digest(&service).await;
    let last = &view["last_digest"];
    assert_eq!(last["text"], "Nothing urgent.");
    assert_eq!(last["harness"], "fake");
    assert_eq!(last["published_at"], "2026-06-01T05:00:00Z");
    // No digest before: the last 24 hours.
    assert_eq!(last["covers_since"], "2026-05-31T05:00:00Z");
    assert_eq!(view["status"], "idle");
    assert_eq!(view["wakeups_today"], 1);

    // The clients heard of it.
    let heard = tokio::time::timeout(TIMEOUT, async {
        while let Some(message) = socket.next().await {
            if let Message::Text(text) = message.unwrap()
                && serde_json::from_str::<Value>(text.as_str()).unwrap()["type"]
                    == "concierge_changed"
            {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(heard, Ok(true));

    // Its notebook is in the data folder; its session folder is gone.
    let notebook = std::fs::read_to_string(env.layout.concierge_notebook()).unwrap();
    assert_eq!(notebook, "seen at 05:00");
    let sessions = env.layout.concierge_sessions();
    assert!(!sessions.exists() || std::fs::read_dir(&sessions).unwrap().next().is_none());

    // The denied permission never reached the inbox; no execution, no task.
    let inbox = service.get("/inbox").await;
    assert!(!inbox.to_string().contains("concierge"), "{inbox}");
    assert_eq!(inbox["items"], json!([]));
    let kanban = service.get("/kanban").await;
    assert!(!kanban.to_string().contains("concierge"), "{kanban}");
    let journal = std::fs::read_to_string(env.layout.concierge_events()).unwrap();
    assert!(journal.contains("\"manual\""), "{journal}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_digest_missed_at_its_time_is_caught_up_at_start() {
    let env = Env::no_repo();
    with_concierge(&env);
    // 10:00: the 09:00 digest of today did not run.
    let service = Running::start(config(&env, DIGEST_SCRIPT, "2026-06-01T10:00:00Z"));
    let view = wait_for_digest(&service).await;
    assert_eq!(view["last_digest"]["text"], "Nothing urgent.");
    assert_eq!(view["next_digest_at"], "2026-06-02T09:00:00Z");
    let journal = std::fs::read_to_string(env.layout.concierge_events()).unwrap();
    assert!(journal.contains("\"catch_up\""), "{journal}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_up_without_digest_fails() {
    let env = Env::no_repo();
    with_concierge(&env);
    let service = Running::start(config(&env, SILENT_SCRIPT, "2026-06-01T05:00:00Z"));
    let (status, _) = digest(&service).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let view = wait_for("a failed wake-up", || async {
        let view = service.get("/concierge").await;
        (view["status"] == "failed").then_some(view)
    })
    .await;
    assert_eq!(view["status_reason"], "no_digest");
    assert_eq!(view["last_digest"], Value::Null);
    assert_eq!(view["wakeups_today"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_daily_budget_refuses_more_wake_ups() {
    let env = Env::no_repo();
    with_concierge(&env);
    let service = Running::start(config(&env, DIGEST_SCRIPT, "2026-06-01T05:00:00Z"));
    let (status, body) = put_settings(&service, |s| {
        s["concierge"]["max_wakeups_per_day"] = json!(1);
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(digest(&service).await.0, StatusCode::ACCEPTED);
    wait_for_digest(&service).await;

    let (status, body) = digest(&service).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(
        body["error"]["code"], "concierge_budget_exhausted",
        "{body}"
    );
    let view = service.get("/concierge").await;
    assert_eq!(view["status"], "budget_exhausted");
    assert_eq!(view["max_wakeups_per_day"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_round_trip_validate_and_apply_at_once() {
    let env = Env::no_repo();
    with_concierge(&env);
    let service = Running::start(config(&env, DIGEST_SCRIPT, "2026-06-01T05:00:00Z"));
    let settings = service.get("/settings").await["settings"].clone();
    assert_eq!(
        settings["concierge"],
        json!({ "enabled": true, "digest_time": "09:00", "max_wakeups_per_day": 20, "max_task_wakeups_per_day": 200, "max_wake_minutes": 5 })
    );

    for bad in [
        json!({ "digest_time": "25:00" }),
        json!({ "max_wakeups_per_day": 0 }),
        json!({ "max_wake_minutes": 61 }),
    ] {
        let (status, body) = put_settings(&service, |s| {
            for (k, v) in bad.as_object().unwrap() {
                s["concierge"][k] = v.clone();
            }
        })
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
        assert_eq!(
            body["error"]["code"], "invalid_concierge_settings",
            "{body}"
        );
    }

    let (status, body) = put_settings(&service, |s| {
        s["concierge"]["digest_time"] = json!("07:30");
        s["concierge"]["enabled"] = json!(false);
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["settings"]["concierge"]["digest_time"], "07:30");
    let view = service.get("/concierge").await;
    assert_eq!(view["enabled"], false);
    assert_eq!(view["status"], "disabled");
    assert_eq!(view["next_digest_at"], Value::Null);
    let (status, body) = digest(&service).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "concierge_disabled");

    put_settings(&service, |s| s["concierge"]["enabled"] = json!(true)).await;
    let view = service.get("/concierge").await;
    assert_eq!(view["status"], "idle");
    assert_eq!(view["next_digest_at"], "2026-06-01T07:30:00Z");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agent_file_is_created_and_patched_with_its_comments() {
    let env = Env::no_repo();
    let service = Running::start(config(&env, DIGEST_SCRIPT, "2026-06-01T05:00:00Z"));

    // No file, and no harness it may choose by itself: off.
    let view = service.get("/concierge").await;
    assert_eq!(view["enabled"], false);
    assert_eq!(view["agent_exists"], false);
    assert_eq!(view["agent"], Value::Null);
    assert_eq!(view["status"], "disabled");
    assert!(
        view["agent_path"]
            .as_str()
            .unwrap()
            .ends_with("concierge.yaml")
    );
    let (status, body) = digest(&service).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "concierge_disabled");
    let (status, body) = service
        .call(
            Method::PUT,
            "/concierge/agent",
            Some(json!({ "effort": "low" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "concierge_missing");

    // Created from the template.
    let (status, body) = service
        .call(
            Method::POST,
            "/concierge/agent",
            Some(json!({ "harness": "fake", "model": "small-1" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(body["hash"].is_string());
    let view = service.get("/concierge").await;
    assert_eq!(view["enabled"], true, "{view}");
    assert_eq!(view["agent"]["model"], "small-1");
    assert_eq!(view["status"], "idle");
    let (status, body) = service
        .call(
            Method::POST,
            "/concierge/agent",
            Some(json!({ "harness": "fake" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "concierge_exists");

    // Patched: comments and instructions are kept; null clears, absent keeps.
    let path = env.root.join("agents/concierge.yaml");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.insert_str(0, "# Mine.\n");
    std::fs::write(&path, &text).unwrap();
    let (status, body) = service
        .call(
            Method::PUT,
            "/concierge/agent",
            Some(json!({ "effort": "low", "model": null })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# Mine.\n"), "{text}");
    assert!(text.contains("post_note"), "{text}");
    assert!(!text.contains("small-1"), "{text}");
    let view = service.get("/concierge").await;
    assert_eq!(view["agent"]["effort"], "low");
    assert_eq!(view["agent"]["model"], Value::Null);
    assert_eq!(view["agent"]["harness"], "fake");

    // A stale hash: nothing is overwritten.
    let (status, body) = service
        .call(
            Method::PUT,
            "/concierge/agent",
            Some(json!({ "effort": "high", "hash": "stale" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "config_conflict");

    // An unknown fallback agent: the existing validation shape.
    let (status, body) = service
        .call(
            Method::PUT,
            "/concierge/agent",
            Some(json!({ "fallback": "nobody" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "invalid_config", "{body}");
}

/// A harness of this machine, whatever the machine that runs the tests has.
struct Installed(HarnessKind);

#[async_trait]
impl Harness for Installed {
    fn kind(&self) -> HarnessKind {
        self.0
    }

    fn is_installed(&self) -> bool {
        true
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        assert_eq!(spec.tools.allow, Some(Vec::new()));
        Ok(Box::new(HangSession))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_file_it_works_by_itself_until_it_is_turned_off() {
    let env = Env::new();
    let agent = "name: mine\nharness: claude\n";
    std::fs::write(env.root.join("agents/mine.yaml"), agent).unwrap();
    let mut registry = HarnessRegistry::new();
    let claude = Arc::new(Installed(HarnessKind::Claude));
    registry.register(HarnessKind::Claude, claude);
    // After the digest time.
    let mut config = config(&env, DIGEST_SCRIPT, "2026-06-01T10:00:00Z");
    config.harnesses = HarnessSetup::Custom(registry);
    let service = Running::start(config);

    let view = service.get("/concierge").await;
    assert_eq!(view["enabled"], true, "{view}");
    assert_eq!(view["automatic"], true);
    assert_eq!(view["agent_exists"], false);
    assert_eq!(view["agent"]["harness"], "claude");
    assert_eq!(view["agent"]["model"], "haiku");
    // No task moved: no digest nobody asked for.
    assert_eq!(view["status"], "idle");
    assert_eq!(view["next_digest_at"], Value::Null);
    assert!(!env.root.join("agents/concierge.yaml").exists());

    put_settings(&service, |s| s["concierge"]["enabled"] = json!(false)).await;
    let view = service.get("/concierge").await;
    assert_eq!(view["enabled"], false, "{view}");
    assert_eq!(digest(&service).await.0, StatusCode::CONFLICT);

    put_settings(&service, |s| s["concierge"]["enabled"] = json!(true)).await;
    assert_eq!(service.get("/concierge").await["wakeups_today"], 0);
    assert_eq!(digest(&service).await.0, StatusCode::ACCEPTED);
    assert_eq!(service.get("/concierge").await["status"], "running");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_concierge_with_tools_is_rejected() {
    let env = Env::no_repo();
    std::fs::write(
        env.root.join("agents/concierge.yaml"),
        "name: concierge\nharness: fake\ntools:\n  allow: [Read]\n",
    )
    .unwrap();
    let service = Running::start(config(&env, DIGEST_SCRIPT, "2026-06-01T05:00:00Z"));
    let view = service.get("/concierge").await;
    assert_eq!(view["agent_exists"], true);
    assert_eq!(view["enabled"], false);
    assert_eq!(view["status"], "disabled");
    assert!(view["agent_error"].is_string(), "{view}");
}

// ---------------------------------------------------------------------------
// Harnesses of their own
// ---------------------------------------------------------------------------

/// A session that never ends its turn (stopped at its deadline).
struct Hang;

struct HangSession;

#[async_trait]
impl Harness for Hang {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    async fn start(&self, _spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        Ok(Box::new(HangSession))
    }
}

#[async_trait]
impl HarnessSession for HangSession {
    fn session_id(&self) -> Option<&str> {
        None
    }

    async fn send(&mut self, _message: UserMessage) -> Result<(), HarnessError> {
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        std::future::pending().await
    }

    async fn answer_permission(
        &mut self,
        _request_id: &str,
        _decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        Ok(())
    }
}

fn config_with(env: &Env, harness: Arc<dyn Harness>) -> ServiceConfig {
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, harness);
    let mut config = config(env, DIGEST_SCRIPT, "2026-06-01T05:00:00Z");
    config.harnesses = HarnessSetup::Custom(registry);
    config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_wake_up_at_a_time() {
    let env = Env::no_repo();
    with_concierge(&env);
    let service = Running::start(config_with(&env, Arc::new(Hang)));
    assert_eq!(digest(&service).await.0, StatusCode::ACCEPTED);
    let (status, body) = digest(&service).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "concierge_busy");
    assert_eq!(service.get("/concierge").await["status"], "running");
}

/// A harness whose sessions reach the concierge tools over MCP, like Claude Code would.
#[derive(Clone, Default)]
struct McpHarness {
    /// What each tool call answered.
    answers: Arc<Mutex<Vec<(String, Value)>>>,
}

struct McpSession {
    url: String,
    token: String,
    answers: Arc<Mutex<Vec<(String, Value)>>>,
    tx: mpsc::UnboundedSender<HarnessEvent>,
    rx: mpsc::UnboundedReceiver<HarnessEvent>,
}

#[async_trait]
impl Harness for McpHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        // The concierge gets no built-in tool and no personal settings.
        assert_eq!(spec.tools.allow, Some(Vec::new()));
        assert!(!spec.user_settings);
        assert!(spec.mcp_servers.is_empty() && spec.skills.is_empty());
        let token = spec.env[honeypot_mcp::TOKEN_ENV_VAR].clone();
        let url = spec.env[ENV_MCP_URL].clone();
        let (tx, rx) = mpsc::unbounded_channel();
        Ok(Box::new(McpSession {
            url,
            token,
            answers: Arc::clone(&self.answers),
            tx,
            rx,
        }))
    }
}

#[async_trait]
impl HarnessSession for McpSession {
    fn session_id(&self) -> Option<&str> {
        None
    }

    async fn send(&mut self, _message: UserMessage) -> Result<(), HarnessError> {
        let (url, token, answers, tx) = (
            self.url.clone(),
            self.token.clone(),
            Arc::clone(&self.answers),
            self.tx.clone(),
        );
        tokio::spawn(async move {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            for (name, arguments) in [
                ("overview", json!({})),
                ("write_artifact", json!({ "name": "x.md", "content": "x" })),
                ("post_note", json!({ "kind": "summary", "text": "x" })),
                (
                    "post_note",
                    json!({ "kind": "digest", "text": "Over MCP." }),
                ),
            ] {
                let response: Value = client
                    .post(&url)
                    .bearer_auth(&token)
                    .json(&json!({
                        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                        "params": { "name": name, "arguments": arguments },
                    }))
                    .send()
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap_or(Value::Null);
                answers.lock().unwrap().push((name.to_owned(), response));
            }
            let _ = tx.send(HarnessEvent::TurnCompleted { usage: None });
        });
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        self.rx.recv().await
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        _decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        Err(HarnessError::UnknownPermission(request_id.to_owned()))
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        Ok(())
    }
}

fn succeeded(answer: &Value) -> bool {
    answer["result"]["isError"] == json!(false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_concierge_reads_and_publishes_over_mcp() {
    let env = Env::no_repo();
    with_concierge(&env);
    let harness = McpHarness::default();
    let service = Running::start(config_with(&env, Arc::new(harness.clone())));
    // A task to report.
    let task = service.new_task("Greet the user").await;

    assert_eq!(digest(&service).await.0, StatusCode::ACCEPTED);
    let view = wait_for_digest(&service).await;
    assert_eq!(view["last_digest"]["text"], "Over MCP.");

    let answers = harness.answers.lock().unwrap().clone();
    let (_, overview) = &answers[0];
    assert!(succeeded(overview), "{overview}");
    let card: Value =
        serde_json::from_str(overview["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let open = card["open_tasks"].as_array().unwrap();
    assert_eq!(open.len(), 1, "{card}");
    assert_eq!(open[0]["title"], "Greet the user");
    assert_eq!(open[0]["link"], format!("task:{PROJECT}/{task}"));
    assert_eq!(card["truncated"], false);
    // The tools of the execution agents are not the concierge's.
    assert!(!succeeded(&answers[1].1), "{}", answers[1].1);
    // Only digests.
    assert!(!succeeded(&answers[2].1), "{}", answers[2].1);
    assert!(succeeded(&answers[3].1), "{}", answers[3].1);
}
