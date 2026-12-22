//! Workstreams (§8 "Workstreams"): child tasks a supervisor delegates to another project,
//! launch approval, progress, routed questions, index rebuild, close and cancel guards.
//!
//! The agents are puppets: test sessions that hold their turn open while the test calls
//! the engine's MCP server with their session token, as a real harness would. Never a
//! real LLM.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use futures_util::StreamExt;
use honeypot_core::HarnessKind;
use honeypot_engine::{ENV_AGENT, ENV_MCP_URL, HarnessRegistry};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, MidTurn, PermissionDecision, SessionSpec,
    UserMessage,
};
use honeypot_service::{HarnessSetup, ServiceConfig};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// `honeypot_mcp::TOKEN_ENV_VAR` (the service does not depend on the MCP crate).
const TOKEN_ENV_VAR: &str = "HONEYPOT_MCP_TOKEN";
const CHILD: &str = "api";

const LEAD: &str = "name: lead\nharness: fake\ninstructions: You lead the work.\n";

const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [fake-analyst]
"#;

// ---------------------------------------------------------------------------
// Puppet harness
// ---------------------------------------------------------------------------

/// One agent session: the test calls its tools and ends its turn.
#[derive(Clone)]
struct Puppet {
    agent: String,
    url: String,
    token: String,
    prompts: Arc<Mutex<Vec<String>>>,
    events: mpsc::UnboundedSender<HarnessEvent>,
    http: reqwest::Client,
}

impl Puppet {
    /// `tools/call`; returns `(is_error, text)`.
    async fn tool(&self, name: &str, arguments: Value) -> (bool, String) {
        let response: Value = self
            .http
            .post(&self.url)
            .bearer_auth(&self.token)
            .json(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: no text in {response}"))
            .to_owned();
        (response["result"]["isError"] == json!(true), text)
    }

    /// A call that must succeed; its JSON result.
    async fn ok(&self, name: &str, arguments: Value) -> Value {
        let (error, text) = self.tool(name, arguments).await;
        assert!(!error, "{name} failed: {text}");
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    }

    /// A call that must fail; its error text.
    async fn refused(&self, name: &str, arguments: Value) -> String {
        let (error, text) = self.tool(name, arguments).await;
        assert!(error, "{name} should fail: {text}");
        text
    }

    fn end_turn(&self) {
        let _ = self.events.send(HarnessEvent::Message {
            text: "Done.".into(),
        });
        let _ = self
            .events
            .send(HarnessEvent::TurnCompleted { usage: None });
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts.lock().unwrap().clone()
    }

    /// Waits until `read_messages` holds a note containing `needle`.
    async fn wait_note(&self, needle: &str) {
        wait_for(&format!("a note with {needle:?}"), || async {
            let read = self
                .ok("read_messages", json!({ "unread_only": false }))
                .await;
            read["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["body"].as_str().unwrap_or_default().contains(needle))
                .then_some(())
        })
        .await;
    }
}

/// Registered *not bridged*: the sessions reach the tools over MCP.
#[derive(Clone, Default)]
struct Puppets {
    started: Arc<Mutex<Vec<Puppet>>>,
}

impl Puppets {
    /// The `nth` session (0-based) of `agent`, once its first turn opened.
    async fn wait(&self, agent: &str, nth: usize) -> Puppet {
        wait_for(&format!("session {nth} of {agent}"), || async {
            self.started
                .lock()
                .unwrap()
                .iter()
                .filter(|p| p.agent == agent)
                .nth(nth)
                .cloned()
        })
        .await
    }
}

struct PuppetSession {
    puppet: Puppet,
    rx: mpsc::UnboundedReceiver<HarnessEvent>,
    registry: Puppets,
    opened: bool,
}

#[async_trait]
impl Harness for Puppets {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let env = |name: &str| {
            spec.env
                .get(name)
                .cloned()
                .ok_or_else(|| HarnessError::Script(format!("no {name} in the env")))
        };
        let (tx, rx) = mpsc::unbounded_channel();
        Ok(Box::new(PuppetSession {
            puppet: Puppet {
                agent: env(ENV_AGENT)?,
                url: env(ENV_MCP_URL)?,
                token: env(TOKEN_ENV_VAR)?,
                prompts: Arc::default(),
                events: tx,
                http: reqwest::Client::builder().no_proxy().build().unwrap(),
            },
            rx,
            registry: self.clone(),
            opened: false,
        }))
    }
}

#[async_trait]
impl HarnessSession for PuppetSession {
    fn session_id(&self) -> Option<&str> {
        None
    }

    fn mid_turn(&self) -> MidTurn {
        MidTurn::Deliver
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        self.puppet.prompts.lock().unwrap().push(message.text);
        if !self.opened {
            self.opened = true;
            let _ = self.puppet.events.send(HarnessEvent::SessionStarted {
                session_id: format!("puppet-{}", self.puppet.agent),
            });
            self.registry
                .started
                .lock()
                .unwrap()
                .push(self.puppet.clone());
        }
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

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

/// Writes the lead agent, the supervised orchestration, the child project (with its
/// own repository) and the parent project's workstream settings.
fn setup(env: &Env, parent_extra: &str) {
    std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
    std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
    let repo = env.tmp.path().join("api-repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "api\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    let dir = env.root.join("projects").join(CHILD);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.yaml"),
        format!(
            "name: API\nrepos:\n  - name: api\n    path: '{}'\ndefault_orchestration: {ORCHESTRATION}\n",
            repo.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    let demo = env.root.join("projects").join(PROJECT).join("project.yaml");
    let mut text = std::fs::read_to_string(&demo).unwrap();
    text.push_str(&format!("delegate_to: [{CHILD}]\n{parent_extra}"));
    std::fs::write(demo, text).unwrap();
}

fn config(env: &Env, puppets: &Puppets) -> ServiceConfig {
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    config
}

struct Setup {
    service: Running,
    puppets: Puppets,
    parent: String,
}

/// A running service, the parent task and (with `lead`) its supervised run started.
async fn start(env: &Env, puppets: Puppets, lead: bool) -> Setup {
    let service = Running::start(config(env, &puppets));
    let parent = service.new_task("Ship the login").await;
    service.post("/projects", json!({ "id": CHILD })).await;
    if lead {
        service
            .post(
                &format!("/projects/{PROJECT}/tasks/{parent}/executions"),
                json!({ "orchestration": "team", "mode": "current_branch" }),
            )
            .await;
    }
    Setup {
        service,
        puppets,
        parent,
    }
}

fn delegate(key: &str) -> Value {
    json!({
        "project": CHILD,
        "key": key,
        "title": format!("API part {key}"),
        "description": "Add the /auth route.",
    })
}

async fn workstreams(service: &Running, parent: &str) -> Value {
    service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}/workstreams"))
        .await
}

/// Delegates `key`, approves its launch and returns `(child task, child agent)`.
async fn launched_child(s: &Setup, lead: &Puppet, key: &str) -> (String, Puppet) {
    let outcome = lead.ok("delegate_task", delegate(key)).await;
    let child = outcome["task"].as_str().unwrap().to_owned();
    let (status, _) = s
        .service
        .call(
            Method::POST,
            &format!("/projects/{CHILD}/tasks/{child}/launch/approve"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let dev = s.puppets.wait("fake-analyst", 0).await;
    (child, dev)
}

async fn questions(service: &Running, parent: &str) -> Vec<Value> {
    service
        .get(&format!(
            "/projects/{PROJECT}/tasks/{parent}/workstream-questions"
        ))
        .await
        .as_array()
        .unwrap()
        .clone()
}

/// Waits for the `nth` question of the parent's workstreams.
async fn question(service: &Running, parent: &str, nth: usize) -> Value {
    wait_for(&format!("question {nth}"), || async {
        questions(service, parent).await.get(nth).cloned()
    })
    .await
}

/// The inbox item of `request`, once it is there.
async fn inbox_item(service: &Running, request: &str) -> Value {
    wait_for(&format!("inbox item {request}"), || async {
        service.get("/inbox").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["request"] == request)
            .cloned()
    })
    .await
}

async fn in_inbox(service: &Running, request: &str) -> bool {
    service.get("/inbox").await["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["request"] == request)
}

/// Starts `ask_parent` in the background (it blocks until answered).
fn ask(dev: &Puppet, text: &str) -> tokio::task::JoinHandle<Value> {
    let dev = dev.clone();
    let text = text.to_owned();
    tokio::spawn(async move { dev.ok("ask_parent", json!({ "question": text })).await })
}

async fn answered(handle: tokio::task::JoinHandle<Value>) -> String {
    let value = tokio::time::timeout(TIMEOUT, handle)
        .await
        .expect("ask_parent returns")
        .unwrap();
    value["answer"].as_str().unwrap().to_owned()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delegated_workstream_runs_after_approval_and_reports_to_its_parent() {
    let env = Env::new();
    setup(&env, "");
    let s = start(&env, Puppets::default(), true).await;
    let service = &s.service;
    let parent = s.parent.clone();
    let lead = s.puppets.wait("lead", 0).await;

    let url = format!(
        "ws://{}/api/v1/events?project={PROJECT}&token={}",
        service.addr, service.token
    );
    let (mut socket, _) = connect_async(url).await.unwrap();

    // Only the projects of `delegate_to`; workstream-only tools are refused to the lead.
    let mut wrong = delegate("self");
    wrong["project"] = json!(PROJECT);
    assert!(
        lead.refused("delegate_task", wrong)
            .await
            .contains("delegate_to")
    );
    lead.refused("report_progress", json!({ "note": "x" }))
        .await;
    lead.refused("ask_parent", json!({ "question": "x" })).await;

    let outcome = lead.ok("delegate_task", delegate("auth")).await;
    assert_eq!(outcome["action"], "created");
    assert_eq!(outcome["pending_approval"], true);
    let child = outcome["task"].as_str().unwrap().to_owned();
    // Same key: nothing new.
    let again = lead.ok("delegate_task", delegate("auth")).await;
    assert_eq!(again["action"], "existing");
    assert_eq!(again["task"], child.as_str());

    // The WebSocket tags the change with the parent task.
    let frame = tokio::time::timeout(TIMEOUT, async {
        while let Some(message) = socket.next().await {
            let Message::Text(text) = message.unwrap() else {
                continue;
            };
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["type"] == "workstream_changed" {
                return frame;
            }
        }
        panic!("the stream closed early");
    })
    .await
    .unwrap();
    assert_eq!(frame["parent_task"], parent.as_str());
    assert_eq!(frame["parent_project"], PROJECT);
    assert_eq!(frame["task"], child.as_str());

    // Listed with its launch waiting; in the inbox under its parent.
    let list = workstreams(service, &parent).await;
    assert_eq!(list["brief"]["total"], 1);
    let ws = &list["workstreams"][0];
    assert_eq!(ws["key"], "auth");
    assert_eq!(ws["launch_pending"], true);
    assert_eq!(ws["family"], "your_turn");
    let launches = service.get("/inbox").await["launches"].clone();
    assert_eq!(launches[0]["task"], child.as_str());
    assert_eq!(launches[0]["parent"]["task"], parent.as_str());
    let view = service
        .get(&format!("/projects/{CHILD}/tasks/{child}"))
        .await;
    assert_eq!(view["parent"]["task"], parent.as_str());
    assert_eq!(view["parent"]["key"], "auth");
    lead.wait_note("waits for the human's approval").await;

    // Approved: the child runs, with the context of its parent.
    service
        .post(
            &format!("/projects/{CHILD}/tasks/{child}/launch/approve"),
            json!({}),
        )
        .await;
    let dev = s.puppets.wait("fake-analyst", 0).await;
    let prompt = dev.prompts()[0].clone();
    let task_md = prompt
        .lines()
        .find_map(|l| l.strip_prefix("Task statement: "))
        .unwrap_or_else(|| panic!("no task statement in {prompt}"));
    let task_md = std::fs::read_to_string(task_md.trim()).unwrap();
    assert!(task_md.contains("## Context"), "{task_md}");
    assert!(task_md.contains("Ship the login"), "{task_md}");
    dev.ok("report_progress", json!({ "note": "routes drafted" }))
        .await;
    lead.wait_note("routes drafted").await;
    let status = lead.ok("task_status", json!({})).await;
    assert_eq!(status["final"], false, "{status}");
    assert_eq!(
        status["workstreams"][0]["last_progress"]["note"],
        "routes drafted"
    );

    // The child writes its plan; its review gate reaches the inbox under the parent.
    dev.ok(
        "write_artifact",
        json!({ "name": "plan.md", "content": "1. Add /auth" }),
    )
    .await;
    dev.end_turn();
    let review = wait_for("the child's review", || async {
        service.get("/inbox").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "review")
            .cloned()
    })
    .await;
    assert_eq!(review["parent"]["task"], parent.as_str());
    let request = review["request"].as_str().unwrap();
    let (code, _) = service
        .call(
            Method::POST,
            &format!("/inbox/{request}/answer"),
            Some(json!({ "kind": "approve" })),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);

    // wait_task returns the final state.
    let done = tokio::time::timeout(TIMEOUT, lead.ok("wait_task", json!({})))
        .await
        .unwrap();
    assert_eq!(done["final"], true, "{done}");
    assert_eq!(done["workstreams"][0]["end"], "done");
    assert_eq!(
        workstreams(service, &parent).await["brief"]["family"],
        "done"
    );

    lead.ok("complete_step", json!({ "summary": "delegated" }))
        .await;
    lead.end_turn();
    let execution = service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await["latest_execution"]
        .as_str()
        .unwrap()
        .to_owned();
    service.wait_for_status(&execution, "succeeded").await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn questions_go_to_the_supervisor_then_to_the_human() {
    let env = Env::new();
    setup(&env, "");
    let s = start(&env, Puppets::default(), true).await;
    let service = &s.service;
    let parent = s.parent.clone();
    let lead = s.puppets.wait("lead", 0).await;
    let (child, dev) = launched_child(&s, &lead, "auth").await;

    // 1. Answered by the supervisor: never in the inbox.
    let pending = ask(&dev, "JWT or session cookie?");
    let q = question(service, &parent, 0).await;
    let id = q["request"].as_str().unwrap().to_owned();
    assert!(q["escalated"].is_null());
    lead.wait_note("JWT or session cookie?").await;
    let status = lead.ok("task_status", json!({ "task": "auth" })).await;
    assert_eq!(status["workstreams"][0]["questions"][0]["id"], id.as_str());
    assert!(!in_inbox(service, &id).await);
    lead.ok("answer_question", json!({ "id": id, "answer": "JWT" }))
        .await;
    assert_eq!(answered(pending).await, "JWT");
    let q = question(service, &parent, 0).await;
    assert_eq!(q["answered_by"], "lead");
    // Answered once: a second answer is refused.
    lead.refused("answer_question", json!({ "id": id, "answer": "cookie" }))
        .await;

    // 2. Escalated by the supervisor: the human answers from the inbox.
    let pending = ask(&dev, "Which token lifetime?");
    let q = question(service, &parent, 1).await;
    let id = q["request"].as_str().unwrap().to_owned();
    lead.ok(
        "escalate_question",
        json!({ "id": id, "note": "a product choice" }),
    )
    .await;
    let item = inbox_item(service, &id).await;
    assert_eq!(item["kind"], "ask_parent");
    assert_eq!(item["agent"], "fake-analyst");
    assert_eq!(item["project"], CHILD);
    assert_eq!(item["parent"]["task"], parent.as_str());
    service
        .post(
            &format!("/inbox/{id}/answer"),
            json!({ "kind": "reply", "text": "One hour" }),
        )
        .await;
    assert_eq!(answered(pending).await, "One hour");
    // The task journal records it just after the agent got it.
    let q = wait_for("the human's answer on the task", || async {
        let q = question(service, &parent, 1).await;
        (!q["answer"].is_null()).then_some(q)
    })
    .await;
    assert_eq!(q["escalated"], "supervisor");
    assert_eq!(q["answer"], "One hour");
    assert!(q["answered_by"].is_null());

    // 3. The human answers first: the supervisor is refused.
    let pending = ask(&dev, "Rate limit?");
    let id = question(service, &parent, 2).await["request"]
        .as_str()
        .unwrap()
        .to_owned();
    service
        .post(
            &format!("/inbox/{id}/answer"),
            json!({ "kind": "reply", "text": "100 per minute" }),
        )
        .await;
    assert_eq!(answered(pending).await, "100 per minute");
    lead.refused("answer_question", json!({ "id": id, "answer": "none" }))
        .await;

    // The human corrects an answer through the message path.
    let (code, error) = service
        .call(
            Method::POST,
            &format!("/projects/{CHILD}/tasks/{child}/workstream-message"),
            Some(json!({ "text": "Make it 60 per minute." })),
        )
        .await;
    assert!(code.is_success(), "{error}");
    dev.wait_note("60 per minute").await;

    // 4. Cancelling the parent with its workstreams cancels the child too.
    let parent_exec = service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await["latest_execution"]
        .as_str()
        .unwrap()
        .to_owned();
    let child_exec = service
        .get(&format!("/projects/{CHILD}/tasks/{child}"))
        .await["latest_execution"]
        .as_str()
        .unwrap()
        .to_owned();
    service
        .post(
            &format!("/executions/{parent_exec}/cancel"),
            json!({ "cancel_workstreams": true }),
        )
        .await;
    service.wait_for_status(&child_exec, "cancelled").await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn questions_reach_the_human_without_a_supervisor_or_after_the_timeout() {
    let env = Env::new();
    // Timeout 0: a question the supervisor leaves is escalated at once.
    setup(&env, "parent_answer_timeout_minutes: 0\n");
    let s = start(&env, Puppets::default(), true).await;
    let service = &s.service;
    let parent = s.parent.clone();
    let lead = s.puppets.wait("lead", 0).await;
    let (_child, dev) = launched_child(&s, &lead, "auth").await;

    let pending = ask(&dev, "Which database?");
    let q = wait_for("the timeout escalation", || async {
        let q = questions(service, &parent).await.first().cloned()?;
        (q["escalated"] == "timeout").then_some(q)
    })
    .await;
    let id = q["request"].as_str().unwrap().to_owned();
    inbox_item(service, &id).await;
    service
        .post(
            &format!("/inbox/{id}/answer"),
            json!({ "kind": "reply", "text": "Postgres" }),
        )
        .await;
    assert_eq!(answered(pending).await, "Postgres");

    // The parent's run ends: no supervisor is left, the question goes to the human.
    lead.ok("complete_step", json!({ "summary": "delegated" }))
        .await;
    lead.end_turn();
    let parent_exec = service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await["latest_execution"]
        .as_str()
        .unwrap()
        .to_owned();
    service.wait_for_status(&parent_exec, "succeeded").await;
    // The parent's own run is done, its workstream is not: the parent stays open.
    let view = service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await;
    assert_eq!(view["column"], "in_progress", "{view}");
    let (code, error) = service
        .call(
            Method::POST,
            &format!("/projects/{PROJECT}/tasks/{parent}/close"),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "workstream_active");
    let pending = ask(&dev, "Which port?");
    let q = wait_for("the second question, escalated", || async {
        let q = questions(service, &parent).await.get(1).cloned()?;
        (!q["escalated"].is_null()).then_some(q)
    })
    .await;
    assert_eq!(q["escalated"], "no_supervisor");
    let id = q["request"].as_str().unwrap().to_owned();
    inbox_item(service, &id).await;
    service
        .post(
            &format!("/inbox/{id}/answer"),
            json!({ "kind": "reply", "text": "8080" }),
        )
        .await;
    assert_eq!(answered(pending).await, "8080");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn manual_workstreams_survive_a_restart_and_respect_the_limits() {
    let env = Env::new();
    setup(&env, "");
    let puppets = Puppets::default();
    let s = start(&env, puppets.clone(), false).await;
    let service = &s.service;
    let parent = s.parent.clone();
    let path = format!("/projects/{PROJECT}/tasks/{parent}/workstreams");

    let created = service
        .post(
            &path,
            json!({ "project": CHILD, "title": "Docs", "key": "docs" }),
        )
        .await;
    let child = created["task"].as_str().unwrap().to_owned();
    // Created by the human: launched like any task, no approval asked.
    assert_eq!(created["launch_pending"], false);
    assert_eq!(created["key"], "docs");
    for (body, code) in [(json!({ "project": CHILD, "title": " " }), "empty_title")] {
        let (status, error) = service.call(Method::POST, &path, Some(body)).await;
        assert!(status.is_client_error(), "{error}");
        assert_eq!(error["error"]["code"], code, "{error}");
    }
    // A workstream cannot have workstreams.
    let (_, error) = service
        .call(
            Method::POST,
            &format!("/projects/{CHILD}/tasks/{child}/workstreams"),
            Some(json!({ "project": PROJECT, "title": "Nested" })),
        )
        .await;
    assert_eq!(error["error"]["code"], "nested_workstream");
    for action in ["approve", "refuse"] {
        let (_, error) = service
            .call(
                Method::POST,
                &format!("/projects/{CHILD}/tasks/{child}/launch/{action}"),
                None,
            )
            .await;
        assert_eq!(error["error"]["code"], "no_launch_request");
    }
    let (_, error) = service
        .call(
            Method::POST,
            &format!("/projects/{CHILD}/tasks/{child}/workstream-message"),
            Some(json!({ "text": "hello" })),
        )
        .await;
    assert_eq!(error["error"]["code"], "workstream_not_running");
    s.service.crash();

    // After a restart the index is rebuilt from the journals.
    let service = Running::start(config(&env, &puppets));
    let list = service.get(&path).await;
    assert_eq!(list["workstreams"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["workstreams"][0]["task"], child.as_str());
    assert_eq!(list["workstreams"][0]["family"], "waiting");
    let view = service
        .get(&format!("/projects/{CHILD}/tasks/{child}"))
        .await;
    assert_eq!(view["parent"]["task"], parent.as_str());
    let view = service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await;
    assert_eq!(view["workstreams"]["total"], 1);
    // A workstream that never started does not hold the parent open.
    let (status, error) = service
        .call(
            Method::POST,
            &format!("/projects/{PROJECT}/tasks/{parent}/close"),
            Some(json!({})),
        )
        .await;
    assert!(status.is_success(), "{error}");
    tokio::time::sleep(Duration::from_millis(10)).await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_parent_summary_lists_its_workstreams_with_the_merge_order() {
    let env = Env::new();
    setup(&env, "");
    let s = start(&env, Puppets::default(), true).await;
    let service = &s.service;
    let parent = s.parent.clone();
    let lead = s.puppets.wait("lead", 0).await;
    let (_child, _dev) = launched_child(&s, &lead, "auth").await;

    lead.ok("complete_step", json!({ "summary": "delegated" }))
        .await;
    lead.end_turn();
    let parent_exec = service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await["latest_execution"]
        .as_str()
        .unwrap()
        .to_owned();
    service.wait_for_status(&parent_exec, "succeeded").await;

    let summary = service
        .get(&format!("/executions/{parent_exec}/artifacts/summary.md"))
        .await;
    let summary = summary.as_str().unwrap();
    assert!(summary.contains("Workstreams"), "{summary}");
    assert!(summary.contains("API part auth"), "{summary}");
    assert!(summary.contains(&format!("project {CHILD}")), "{summary}");
    assert!(summary.contains("in progress"), "{summary}");
    assert!(
        summary.contains("Merge after the pull request of \"Ship the login\""),
        "{summary}"
    );
    let list = workstreams(service, &parent).await;
    assert_eq!(list["workstreams"][0]["consumes_parent_branch"], true);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resumed_supervisor_gets_the_state_of_its_workstreams() {
    let env = Env::new();
    setup(&env, "");
    let puppets = Puppets::default();
    let s = start(&env, puppets.clone(), true).await;
    let parent = s.parent.clone();
    let lead = s.puppets.wait("lead", 0).await;
    let (_child, _dev) = launched_child(&s, &lead, "auth").await;
    let parent_exec = s
        .service
        .get(&format!("/projects/{PROJECT}/tasks/{parent}"))
        .await["latest_execution"]
        .as_str()
        .unwrap()
        .to_owned();
    s.service.crash();

    let service = Running::start(config(&env, &puppets));
    service.wait_for_status(&parent_exec, "interrupted").await;
    service
        .post(&format!("/executions/{parent_exec}/resume"), json!({}))
        .await;
    let lead = puppets.wait("lead", 1).await;
    let prompt = wait_for("the supervisor prompt", || async {
        lead.prompts().first().cloned()
    })
    .await;
    assert!(prompt.contains("Workstreams after the restart"), "{prompt}");
    assert!(prompt.contains("API part auth"), "{prompt}");
    assert!(prompt.contains("\"key\": \"auth\""), "{prompt}");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn question_timeouts_are_rearmed_after_a_restart() {
    let env = Env::new();
    setup(&env, "");
    let puppets = Puppets::default();
    let s = start(&env, puppets.clone(), true).await;
    let parent = s.parent.clone();
    let lead = s.puppets.wait("lead", 0).await;
    let (_child, dev) = launched_child(&s, &lead, "auth").await;
    let _pending = ask(&dev, "Which database?");
    let q = question(&s.service, &parent, 0).await;
    assert!(q["escalated"].is_null(), "{q}");
    s.service.crash();

    // Time left (10 minutes by default): the question still waits for a supervisor.
    let service = Running::start(config(&env, &puppets));
    let q = question(&service, &parent, 0).await;
    assert!(q["escalated"].is_null(), "{q}");
    service.crash();

    // The delay ran out while the service was down: the human gets it at start-up.
    let demo = env.root.join("projects").join(PROJECT).join("project.yaml");
    let mut text = std::fs::read_to_string(&demo).unwrap();
    text.push_str("parent_answer_timeout_minutes: 0\n");
    std::fs::write(demo, text).unwrap();
    let service = Running::start(config(&env, &puppets));
    let q = question(&service, &parent, 0).await;
    assert_eq!(q["escalated"], "timeout", "{q}");
    service.shutdown();
}
