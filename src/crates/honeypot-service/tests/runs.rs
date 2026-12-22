//! Runs that agents start inside their task (§8, `start_run`): the service finds the recipe,
//! enforces the limits, gives back the run a key already has, and stops the runs of a run
//! that is over.
//!
//! The agents are puppets: test sessions that hold their turn open while the test calls
//! the engine's MCP server with their session token, as a real harness would. Never a
//! real LLM.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::{ENV_AGENT, ENV_MCP_URL, HarnessRegistry};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, MidTurn, PermissionDecision, SessionSpec,
    UserMessage,
};
use honeypot_service::{HarnessSetup, ServiceConfig};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// `honeypot_mcp::TOKEN_ENV_VAR` (the service does not depend on the MCP crate).
const TOKEN_ENV_VAR: &str = "HONEYPOT_MCP_TOKEN";
/// Another project, with its own repository.
const OTHER: &str = "api";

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

/// Writes the lead agent, the supervised orchestration and the other project.
fn setup(env: &Env) {
    std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
    std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
    let repo = env.tmp.path().join("api-repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "api\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    let dir = env.root.join("projects").join(OTHER);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.yaml"),
        format!(
            "name: API\nrepos:\n  - name: api\n    path: '{}'\ndefault_orchestration: {ORCHESTRATION}\n",
            repo.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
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
    task: String,
    /// The run of the lead.
    run: String,
}

/// A running service, and a task whose supervised run is started.
async fn start(env: &Env) -> Setup {
    setup(env);
    let puppets = Puppets::default();
    let service = Running::start(config(env, &puppets));
    let task = service.new_task("Ship the login").await;
    service.post("/projects", json!({ "id": OTHER })).await;
    let run = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": "team" }),
        )
        .await;
    Setup {
        service,
        puppets,
        task,
        run: run["id"].as_str().unwrap().to_owned(),
    }
}

fn part(key: &str) -> Value {
    json!({
        "key": key,
        "title": format!("Part {key}"),
        "prompt": "Add the /auth route.",
        "orchestration": ORCHESTRATION,
    })
}

fn run_id(started: &Value) -> String {
    started["run_id"].as_str().unwrap().to_owned()
}

/// The answer that approves the plan of `run`.
async fn approve(service: &Running, run: &str) {
    let request = wait_for("the review of the run", || async {
        service.get("/inbox").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["execution"] == run)
            .cloned()
    })
    .await;
    assert_eq!(request["origin"]["title"], "Part auth");
    service
        .post(
            &format!("/inbox/{}/answer", request["request"].as_str().unwrap()),
            json!({ "kind": "approve" }),
        )
        .await;
}

/// The writer of the plan does its work.
async fn write_plan(dev: &Puppet) {
    dev.ok(
        "write_artifact",
        json!({ "name": "plan.md", "content": "1. Print hello" }),
    )
    .await;
    dev.end_turn();
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_of_an_agent_belongs_to_the_same_task() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;

    let started = lead.ok("start_run", part("auth")).await;
    assert_eq!(started["existing"], false, "{started}");
    let child = run_id(&started);
    let dev = s.puppets.wait("fake-analyst", 0).await;
    let prompt = wait_for("the prompt", || async { dev.prompts().first().cloned() }).await;
    assert!(prompt.contains("Add the /auth route."), "{prompt}");
    let artifacts = env.folder_of(&child).run_artifacts(&child.as_str().into());
    let statement = std::fs::read_to_string(artifacts.join("task.md")).unwrap();
    assert!(statement.contains("> # Ship the login"), "{statement}");

    // One task, whose latest run is still the one of the human.
    let tasks = s.service.get("/tasks").await;
    assert_eq!(tasks.as_array().unwrap().len(), 1, "{tasks}");
    let path = format!("/tasks/{}", s.task);
    let task = s.service.get(&path).await;
    assert_eq!(task["latest_execution"], s.run.as_str());
    assert_eq!(task["executions"].as_array().unwrap().len(), 2);
    let view = s.service.get(&format!("/executions/{child}")).await;
    assert_eq!(view["origin"]["execution"], s.run.as_str());
    assert_eq!(view["origin"]["agent"], "lead-1");
    assert_eq!(view["origin"]["key"], "auth");
    let view = s.service.get(&format!("/executions/{}", s.run)).await;
    assert!(view["origin"].is_null());
    assert_eq!(view["runs"][0]["id"], child.as_str());

    // The same key never starts two runs.
    let again = lead.ok("start_run", part("auth")).await;
    assert_eq!(again["existing"], true);
    assert_eq!(run_id(&again), child);

    // A run that waits for the human makes the whole task wait.
    write_plan(&dev).await;
    wait_for("the task waits", || async {
        (s.service.get(&path).await["status"] == "waiting_review").then_some(())
    })
    .await;
    approve(&s.service, &child).await;
    s.service.wait_for_status(&child, "succeeded").await;
    assert_eq!(s.service.get(&path).await["status"], "running");
    let done = lead.ok("start_run", part("auth")).await;
    assert_eq!(run_id(&done), child);

    // Cancelling the run stops those of its agents; a cancelled one can start again.
    let second = run_id(&lead.ok("start_run", part("docs")).await);
    s.puppets.wait("fake-analyst", 1).await;
    s.service
        .post(&format!("/executions/{second}/cancel"), json!({}))
        .await;
    s.service.wait_for_status(&second, "cancelled").await;
    let third = run_id(&lead.ok("start_run", part("docs")).await);
    assert_ne!(third, second);
    s.service
        .post(&format!("/executions/{}/cancel", s.run), json!({}))
        .await;
    s.service.wait_for_status(&third, "cancelled").await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_service_checks_the_project_the_recipe_and_the_limits() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;

    let unknown = json!({ "key": "a", "prompt": "Do it.", "orchestration": "nope" });
    let error = lead.refused("start_run", unknown).await;
    assert!(error.contains("nope"), "{error}");
    // The demo project has no default recipe.
    let error = lead
        .refused("start_run", json!({ "key": "a", "prompt": "Do it." }))
        .await;
    assert!(error.contains(ORCHESTRATION), "{error}");

    // Only the projects the human linked to the task.
    let other = json!({ "key": "api", "prompt": "Do it.", "project": OTHER });
    let error = lead.refused("start_run", other.clone()).await;
    assert!(error.contains("not linked"), "{error}");
    let (status, _) = s
        .service
        .call(
            Method::PUT,
            &format!("/tasks/{}/projects", s.task),
            Some(json!({ "projects": [PROJECT, OTHER] })),
        )
        .await;
    assert!(status.is_success());
    let started = lead.ok("start_run", other).await;
    assert_eq!(started["orchestration"], ORCHESTRATION);
    let view = s
        .service
        .get(&format!("/executions/{}", run_id(&started)))
        .await;
    assert_eq!(view["project"], OTHER);
    let repos = view["workspace"]["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 1, "{repos:?}");
    assert_eq!(repos[0]["name"], "api");

    // Two levels below the run of the human, no more.
    let nested = |key: &str| json!({ "key": key, "prompt": "Lead it.", "orchestration": "team" });
    lead.ok("start_run", nested("one")).await;
    let below = s.puppets.wait("lead", 1).await;
    below.ok("start_run", nested("two")).await;
    let deepest = s.puppets.wait("lead", 2).await;
    let error = deepest.refused("start_run", nested("three")).await;
    assert!(error.contains("nested"), "{error}");

    // Ten runs in all: three are there.
    for n in 0..7 {
        lead.ok("start_run", part(&format!("p{n}"))).await;
    }
    let error = below.refused("start_run", part("more")).await;
    assert!(error.contains("10 runs"), "{error}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_the_same_key_goes_on_with_the_interrupted_run() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let child = run_id(&lead.ok("start_run", part("auth")).await);
    s.puppets.wait("fake-analyst", 0).await;
    let (puppets, run) = (s.puppets, s.run);
    s.service.crash();

    let service = Running::start(config(&env, &puppets));
    service.wait_for_status(&run, "interrupted").await;
    service.wait_for_status(&child, "interrupted").await;
    service
        .post(&format!("/executions/{run}/resume"), json!({}))
        .await;
    let lead = puppets.wait("lead", 1).await;
    let prompt = wait_for("the supervisor prompt", || async {
        lead.prompts().first().cloned()
    })
    .await;
    assert!(prompt.contains("Runs after the restart"), "{prompt}");
    assert!(prompt.contains("\"key\": \"auth\""), "{prompt}");

    let again = lead.ok("start_run", part("auth")).await;
    assert_eq!(again["existing"], true);
    assert_eq!(run_id(&again), child);
    let dev = puppets.wait("fake-analyst", 1).await;
    let prompt = wait_for("the prompt", || async { dev.prompts().first().cloned() }).await;
    assert!(prompt.contains("Add the /auth route."), "{prompt}");
    write_plan(&dev).await;
    approve(&service, &child).await;
    service.wait_for_status(&child, "succeeded").await;
    service.shutdown();
}
