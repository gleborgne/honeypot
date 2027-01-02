//! End-to-end: the engine runs the real internal MCP server over HTTP, and test
//! harness sessions play the agents by calling its tools with their session token
//! (as Claude Code or Codex would), never through the event stream.

mod traces;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::*;
use async_trait::async_trait;
use honeypot_core::{
    ExecutionEvent, ExecutionStatus, HarnessKind, HumanAnswer, PermissionDecision,
};
use honeypot_engine::scheduler::{SchedulerHandle, SchedulerLimits};
use honeypot_engine::{
    ENV_AGENT, ENV_MCP_URL, Engine, EngineConfig, EngineEvent, HarnessRegistry, WorkspaceMode,
};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, OwnMeans,
    PermissionDecision as HarnessDecision, SessionSpec, UserMessage,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

// ---------------------------------------------------------------------------
// An agent that talks to the MCP server over HTTP
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Agent {
    client: reqwest::Client,
    url: String,
    token: String,
    prompt: String,
    resume: Option<String>,
    results: Arc<Mutex<BTreeMap<String, Value>>>,
}

impl Agent {
    /// One JSON-RPC request; returns the HTTP status and the body.
    async fn rpc(&self, method: &str, params: Value) -> (u16, Value) {
        rpc(&self.client, &self.url, &self.token, method, params).await
    }

    /// `tools/call`; returns the whole JSON-RPC response.
    async fn tool(&self, name: &str, arguments: Value) -> Value {
        self.rpc("tools/call", json!({"name": name, "arguments": arguments}))
            .await
            .1
    }

    /// `tools/call` that must succeed; returns its JSON result, parsed from the text block.
    async fn ok(&self, name: &str, arguments: Value) -> Value {
        let response = self.tool(name, arguments).await;
        assert_eq!(
            response["result"]["isError"],
            json!(false),
            "{name} failed: {response}"
        );
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: no text block in {response}"));
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: text is not JSON: {e}"))
    }

    fn record(&self, key: &str, value: Value) {
        self.results.lock().unwrap().insert(key.to_owned(), value);
    }
}

async fn rpc(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    method: &str,
    params: Value,
) -> (u16, Value) {
    let response = client
        .post(url)
        .bearer_auth(token)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let body = response.text().await.unwrap();
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

type BoxFut = Pin<Box<dyn Future<Output = String> + Send>>;
type Script = Arc<dyn Fn(Agent) -> BoxFut + Send + Sync>;

#[derive(Debug, Clone)]
struct SessionLog {
    id: String,
    resume: Option<String>,
    token: String,
    prompts: Vec<String>,
    stopped: bool,
}

/// Harness registered as *not bridged*: its sessions reach the tools over MCP.
#[derive(Clone, Default)]
struct HttpHarness {
    scripts: Arc<Mutex<HashMap<String, Script>>>,
    sessions: Arc<Mutex<Vec<Arc<Mutex<SessionLog>>>>>,
    results: Arc<Mutex<BTreeMap<String, Value>>>,
    own: OwnMeans,
}

impl HttpHarness {
    fn script<F, Fut>(&self, agent: &str, f: F)
    where
        F: Fn(Agent) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = String> + Send + 'static,
    {
        let script: Script = Arc::new(move |agent| Box::pin(f(agent)));
        self.scripts
            .lock()
            .unwrap()
            .insert(agent.to_owned(), script);
    }

    fn sessions(&self) -> Vec<SessionLog> {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.lock().unwrap().clone())
            .collect()
    }

    fn result(&self, key: &str) -> Value {
        self.results
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .unwrap_or_else(|| panic!("no result {key}"))
    }
}

#[async_trait]
impl Harness for HttpHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    fn own_means(&self, _tools: &honeypot_core::ToolSelection) -> OwnMeans {
        self.own
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let agent = spec.env.get(ENV_AGENT).cloned().unwrap_or_default();
        let script = self
            .scripts
            .lock()
            .unwrap()
            .get(&agent)
            .cloned()
            .ok_or_else(|| HarnessError::Script(format!("no script for {agent}")))?;
        let token = spec
            .env
            .get(honeypot_mcp::TOKEN_ENV_VAR)
            .cloned()
            .ok_or_else(|| HarnessError::Script("no MCP token in the env".into()))?;
        let url = spec
            .env
            .get(ENV_MCP_URL)
            .cloned()
            .ok_or_else(|| HarnessError::Script("no MCP URL in the env".into()))?;
        // The MCP config must carry the same token as the env.
        let config = spec.mcp_config.clone().unwrap_or_default().to_string();
        assert!(config.contains(&token), "MCP config without the token");
        let mut sessions = self.sessions.lock().unwrap();
        let log = Arc::new(Mutex::new(SessionLog {
            id: format!("sess-{}", sessions.len() + 1),
            resume: spec.resume.clone(),
            token: token.clone(),
            prompts: Vec::new(),
            stopped: false,
        }));
        sessions.push(Arc::clone(&log));
        let (tx, rx) = mpsc::unbounded_channel();
        Ok(Box::new(HttpSession {
            script,
            agent: Agent {
                client: reqwest::Client::new(),
                url,
                token,
                prompt: String::new(),
                resume: spec.resume,
                results: Arc::clone(&self.results),
            },
            log,
            tx,
            rx,
            task: None,
        }))
    }
}

struct HttpSession {
    script: Script,
    agent: Agent,
    log: Arc<Mutex<SessionLog>>,
    tx: mpsc::UnboundedSender<HarnessEvent>,
    rx: mpsc::UnboundedReceiver<HarnessEvent>,
    task: Option<JoinHandle<()>>,
}

#[async_trait]
impl HarnessSession for HttpSession {
    fn session_id(&self) -> Option<&str> {
        None
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let text = message.text;
        let id = {
            let mut log = self.log.lock().unwrap();
            log.prompts.push(text.clone());
            log.id.clone()
        };
        let mut agent = self.agent.clone();
        agent.prompt = text;
        let script = Arc::clone(&self.script);
        let tx = self.tx.clone();
        self.task = Some(tokio::spawn(async move {
            let _ = tx.send(HarnessEvent::SessionStarted { session_id: id });
            let message = script(agent).await;
            let _ = tx.send(HarnessEvent::Message { text: message });
            let _ = tx.send(HarnessEvent::TurnCompleted { usage: None });
        }));
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        self.rx.recv().await
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        _decision: HarnessDecision,
    ) -> Result<(), HarnessError> {
        Err(HarnessError::UnknownPermission(request_id.to_owned()))
    }

    /// Like killing the process: in-flight HTTP calls are dropped.
    async fn stop(&mut self) -> Result<(), HarnessError> {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.log.lock().unwrap().stopped = true;
        Ok(())
    }
}

fn fixture(
    http: &HttpHarness,
    agents: &[(&str, &str)],
    orchestrations: &[(&str, &str)],
    limits: SchedulerLimits,
) -> Fixture {
    let harness = http.clone();
    Fixture::custom_no_repos(agents, orchestrations, move |layout, _router, git_host| {
        let mut harnesses = HarnessRegistry::new();
        harnesses.register(HarnessKind::Fake, Arc::new(harness));
        let config = EngineConfig::new(layout, harnesses)
            .with_scheduler(SchedulerHandle::new(limits))
            .with_git_host(git_host)
            .with_mcp("127.0.0.1:0".parse().unwrap());
        Engine::try_new(config).expect("engine with MCP server")
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

const E2E: &str = r#"
name: e2e
steps:
  - id: work
    type: agent
    agent: dev
    output: plan.md
  - id: team
    type: supervised
    supervisor: lead
    allowed_agents: [helper]
    output: report.md
"#;

const DEV_POLICY: &str = "permissions:\n  run_commands: ['cargo *']\n  git_push: deny\n";

fn permission(tool: &str, command: &str) -> Value {
    json!({"tool_name": tool, "input": {"command": command}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_use_the_tools_over_http_with_their_token() {
    let http = HttpHarness::default();
    http.script("dev", |a: Agent| async move {
        let tools = a.rpc("tools/list", json!({})).await.1;
        a.record("dev_tools", tools["result"]["tools"].clone());
        a.ok(
            "write_artifact",
            json!({"name": "plan.md", "content": "1. greet"}),
        )
        .await;
        let allowed = a
            .ok("request_permission", permission("Bash", "cargo test"))
            .await;
        a.record("policy_allow", allowed);
        let denied = a
            .ok(
                "request_permission",
                permission("Bash", "git push origin main"),
            )
            .await;
        a.record("policy_deny", denied);
        let asked = a
            .ok("request_permission", permission("Bash", "npm install"))
            .await;
        a.record("human_allow", asked);
        let learned = a
            .ok("request_permission", permission("Bash", "npm install"))
            .await;
        a.record("learned_allow", learned);
        let answer = a
            .ok(
                "ask_human",
                json!({"question": "Which color?", "options": ["blue", "red"]}),
            )
            .await;
        a.record("answer", answer);
        a.record(
            "dev_spawn",
            a.tool("spawn_agent", json!({"profile": "nobody", "task": "x"}))
                .await,
        );
        a.record("dev_token", json!(a.token));
        "plan written".to_owned()
    });
    http.script("lead", |a: Agent| async move {
        let tools = a.rpc("tools/list", json!({})).await.1;
        a.record("lead_tools", tools["result"]["tools"].clone());
        let spawned = a
            .ok(
                "spawn_agent",
                json!({"profile": "helper", "task": "write the report"}),
            )
            .await;
        let id = spawned["agent_id"].as_str().unwrap().to_owned();
        let waited = a.ok("wait_agent", json!({"agent_id": id})).await;
        a.record("waited", waited);
        a.ok("complete_step", json!({"summary": "report written"}))
            .await;
        "team done".to_owned()
    });
    http.script("helper", |a: Agent| async move {
        a.ok(
            "write_artifact",
            json!({"name": "report.md", "content": "all good"}),
        )
        .await;
        a.record(
            "helper_complete",
            a.tool("complete_step", json!({"summary": "nope"})).await,
        );
        "report written".to_owned()
    });

    let f = fixture(
        &http,
        &[("dev", DEV_POLICY), ("lead", ""), ("helper", "")],
        &[("e2e", E2E)],
        SchedulerLimits::default(),
    );
    let registry = f.engine.mcp_sessions().expect("MCP server running");
    assert!(f.engine.mcp_url().unwrap().ends_with("/mcp"));
    let mut rx = f.engine.subscribe();
    let mut learned_rx = f.engine.subscribe();
    let handle = f.start("e2e", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();

    // Only `npm install` reaches the human: the policy decides the others.
    let (request, tool, input) = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested {
            request,
            tool,
            input,
            ..
        } => Some((request.clone(), tool.clone(), input.clone())),
        _ => None,
    })
    .await;
    assert_eq!(tool, "Bash");
    assert_eq!(input, json!({"command": "npm install"}));
    assert_eq!(registry.len(), 1, "one live session token");
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowAlwaysAgent)
        .unwrap();

    let (question, _, _) = next_human(&mut rx, &id).await;
    f.engine
        .answer_human(
            &id,
            &question,
            HumanAnswer::Reply {
                text: "blue".into(),
            },
        )
        .unwrap();

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    // write_artifact
    assert_eq!(
        std::fs::read_to_string(f.artifacts_dir(&id).join("plan.md")).unwrap(),
        "1. greet"
    );
    assert!(f.artifacts_dir(&id).join("report.md").is_file());
    // request_permission: policy allow, policy deny, human ask, learned rule.
    let original = json!({"command": "cargo test"});
    assert_eq!(
        http.result("policy_allow"),
        json!({"behavior": "allow", "updatedInput": original})
    );
    assert_eq!(http.result("policy_deny")["behavior"], "deny");
    assert!(http.result("policy_deny")["message"].is_string());
    assert_eq!(http.result("human_allow")["behavior"], "allow");
    assert_eq!(http.result("learned_allow")["behavior"], "allow");
    let journal = f.journal(&id);
    let asked = journal
        .iter()
        .filter(|e| matches!(e.event, ExecutionEvent::PermissionRequested { .. }))
        .count();
    assert_eq!(asked, 1, "only the uncovered request is journaled");
    let mut learned = None;
    while let Ok(event) = learned_rx.try_recv() {
        if let EngineEvent::PermissionLearned {
            agent, rule, scope, ..
        } = event
        {
            learned = Some((agent, rule, scope));
        }
    }
    let (agent, rule, scope) = learned.expect("PermissionLearned emitted");
    assert_eq!(agent, "dev");
    assert_eq!(scope, honeypot_core::LearnScope::Agent);
    assert_eq!(
        serde_json::to_value(&rule).unwrap(),
        json!({"run_commands": ["npm install"]})
    );
    // ask_human, answered through Engine::answer_human.
    assert_eq!(http.result("answer"), json!({"answer": "blue"}));
    // Every agent may create agents; `complete_step` belongs to supervisors.
    let names = |key: &str| -> Vec<String> {
        http.result(key)
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(names("dev_tools").contains(&"spawn_agent".to_owned()));
    assert!(!names("dev_tools").contains(&"complete_step".to_owned()));
    assert!(names("lead_tools").contains(&"spawn_agent".to_owned()));
    assert_eq!(http.result("dev_spawn")["result"]["isError"], true);
    assert_eq!(http.result("helper_complete")["error"]["code"], -32602);
    assert_eq!(http.result("waited")["status"], "done");
    // Tokens: one per session, all revoked once the sessions ended.
    let sessions = http.sessions();
    assert_eq!(sessions.len(), 3);
    assert!(sessions.iter().all(|s| s.stopped));
    assert_eq!(registry.len(), 0);
    let dev_token = http.result("dev_token");
    let (status, _) = rpc(
        &reqwest::Client::new(),
        &f.engine.mcp_url().unwrap(),
        dev_token.as_str().unwrap(),
        "tools/list",
        json!({}),
    )
    .await;
    assert_eq!(status, 401, "revoked token is refused");
}

/// The tools a session is shown, and its prompt.
type Seen = (Vec<Value>, String);

/// What a chain of agents sees, from the first to the deepest.
async fn tools_of_a_chain(own: OwnMeans) -> Vec<Seen> {
    let http = HttpHarness {
        own,
        ..HttpHarness::default()
    };
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let log = Arc::clone(&seen);
    http.script("dev", move |a: Agent| {
        let log = Arc::clone(&log);
        async move {
            let tools = a.rpc("tools/list", json!({})).await.1;
            let tools = tools["result"]["tools"].as_array().unwrap().clone();
            log.lock().unwrap().push((tools, a.prompt.clone()));
            let child = json!({"profile": "dev", "task": "go deeper"});
            let r = a.tool("spawn_agent", child).await;
            if r["result"]["isError"] == json!(false) {
                let text = r["result"]["content"][0]["text"].as_str().unwrap();
                let child: Value = serde_json::from_str(text).unwrap();
                a.ok("wait_agent", json!({"agent_id": child["agent_id"]}))
                    .await;
            }
            "done".to_owned()
        }
    });
    let f = fixture(
        &http,
        &[("dev", "")],
        &[("chain", CHAIN)],
        SchedulerLimits::default(),
    );
    let state = finish(f.start("chain", WorkspaceMode::CurrentBranch)).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 4, "the first agent and three levels under it");
    seen
}

const CHAIN: &str = r#"
name: chain
steps:
  - id: work
    type: agent
    agent: dev
"#;

fn named(tools: &[Value]) -> Vec<&str> {
    tools.iter().map(|t| t["name"].as_str().unwrap()).collect()
}

/// What a session reads at each start: the size of the list as it is sent.
fn size(tools: &[Value]) -> usize {
    json!(tools).to_string().len()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_sees_only_the_tools_it_can_use() {
    let own = OwnMeans {
        plan: true,
        permissions: true,
    };
    let (plain, native) =
        tokio::join!(tools_of_a_chain(OwnMeans::default()), tools_of_a_chain(own));
    let every: Vec<&str> = named(&plain[0].0);
    for tool in ["request_permission", "report_progress", "spawn_agent"] {
        assert!(every.contains(&tool), "{tool}");
        assert_eq!(
            named(&native[0].0).contains(&tool),
            tool != "request_permission",
            "{tool}"
        );
    }
    for chain in [&plain, &native] {
        let deepest = named(&chain[3].0);
        for tool in ["spawn_agent", "create_worktree", "wait_agent", "stop_agent"] {
            assert!(named(&chain[2].0).contains(&tool), "{tool}");
            assert!(!deepest.contains(&tool), "{tool}");
        }
        // Nobody is told to use a tool it does not see.
        for (tools, prompt) in chain {
            let shown = named(tools);
            for tool in &every {
                assert!(
                    shown.contains(tool) || !prompt.contains(tool),
                    "{tool} is named but not shown: {prompt}"
                );
            }
        }
    }
    let sizes = [&plain[0], &native[0], &plain[3], &native[3]].map(|(tools, _)| size(tools));
    println!("size of the tools, bytes: {sizes:?}");
    // The deepest agent of a harness that does things by itself reads a quarter less.
    assert!(sizes[3] * 4 < sizes[0] * 3, "{sizes:?}");
}

const ASK: &str = r#"
name: ask
steps:
  - id: work
    type: agent
    agent: asker
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_human_wait_parks_the_agent_and_resumes_its_session() {
    let http = HttpHarness::default();
    http.script("asker", |a: Agent| async move {
        if a.resume.is_some() {
            return format!("resumed with: {}", a.prompt);
        }
        // Blocks until the engine stops this session (long wait).
        a.tool("ask_human", json!({"question": "Pick a color"}))
            .await;
        "unreachable".to_owned()
    });
    let limits = SchedulerLimits::default().with_long_wait_after(Duration::from_millis(100));
    let f = fixture(&http, &[("asker", "")], &[("ask", ASK)], limits);
    let registry = f.engine.mcp_sessions().unwrap();
    let mut rx = f.engine.subscribe();
    let handle = f.start("ask", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;

    // The agent process is stopped while the question is pending.
    tokio::time::timeout(TIMEOUT, async {
        while !http.sessions().first().is_some_and(|s| s.stopped) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("agent parked in time");
    assert_eq!(registry.len(), 0, "token revoked while parked");

    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reply {
                text: "green".into(),
            },
        )
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let sessions = http.sessions();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[1].resume.as_deref(), Some(sessions[0].id.as_str()));
    assert_ne!(sessions[0].token, sessions[1].token);
    let prompt = &sessions[1].prompts[0];
    assert!(
        prompt.contains("Pick a color") && prompt.contains("green"),
        "{prompt}"
    );
    assert_eq!(registry.len(), 0);
}

/// The refusal comes from HoneyPot, whatever the rights: the agent is told what to do instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_in_the_artifacts_folder_is_refused_with_the_way_out() {
    let http = HttpHarness::default();
    http.script("asker", |a: Agent| async move {
        let (_, statement) = a.prompt.split_once("Task statement: ").unwrap();
        let statement = std::path::Path::new(statement.lines().next().unwrap());
        let write = |dir: &std::path::Path| {
            let input = json!({"file_path": dir.join("audit.md"), "content": "x"});
            json!({"tool_name": "Write", "input": input})
        };
        let refused = write(statement.parent().unwrap());
        let refused = a.ok("request_permission", refused).await;
        a.record("artifact", refused.clone());
        // The refusal itself names the folder where the file may go.
        let why = refused["message"].as_str().unwrap();
        let (_, drafts) = why.split_once("write the file in `").expect("the way out");
        let drafts = write(std::path::Path::new(drafts.split('`').next().unwrap()));
        a.record("draft", a.ok("request_permission", drafts).await);
        "done".to_owned()
    });
    let agents = [("asker", "permissions:\n  edit_files: allow\n")];
    let f = fixture(&http, &agents, &[("ask", ASK)], SchedulerLimits::default());
    let state = finish(f.start("ask", WorkspaceMode::CurrentBranch)).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let refused = http.result("artifact");
    assert_eq!(refused["behavior"], "deny");
    let why = refused["message"].as_str().unwrap();
    assert!(
        why.contains("write_artifact") && why.contains("drafts"),
        "{why}"
    );
    assert_eq!(http.result("draft")["behavior"], "allow");
}

const LEAD_ONLY: &str = r#"
name: lead-only
steps:
  - id: work
    type: supervised
    supervisor: boss
    allowed_agents: [helper]
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_sleep_stops_the_process_and_the_session_goes_on_with_the_news() {
    let http = HttpHarness::default();
    let release = Arc::new(tokio::sync::Notify::new());
    http.script("boss", |a: Agent| async move {
        if a.resume.is_none() {
            a.ok("spawn_agent", json!({"profile": "helper", "task": "Dig."}))
                .await;
            return "waiting".to_owned();
        }
        if a.prompt.contains("found gold") {
            a.ok("complete_step", json!({"summary": "gold"})).await;
        }
        "noted".to_owned()
    });
    let gate = Arc::clone(&release);
    http.script("helper", move |_| {
        let gate = Arc::clone(&gate);
        async move {
            gate.notified().await;
            "found gold".to_owned()
        }
    });
    let limits = SchedulerLimits::default().with_long_wait_after(Duration::from_millis(100));
    let f = fixture(
        &http,
        &[("boss", ""), ("helper", "")],
        &[("lead-only", LEAD_ONLY)],
        limits,
    );
    let registry = f.engine.mcp_sessions().unwrap();
    let handle = f.start("lead-only", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let stopped = |n: usize| {
        let http = http.clone();
        async move {
            tokio::time::timeout(TIMEOUT, async {
                loop {
                    let sessions = http.sessions();
                    let boss = |s: &&SessionLog| !s.prompts.iter().any(|p| p.contains("Dig."));
                    if sessions.iter().filter(boss).filter(|s| s.stopped).count() == n {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("process stopped in time");
        }
    };
    stopped(1).await;
    assert_eq!(registry.len(), 1, "only the helper has a live token");

    // Without a process, it still reads what the human writes.
    let sent = f
        .engine
        .send_message(
            &id,
            "boss-1",
            UserMessage::text("Hurry up.".to_owned()),
            false,
        )
        .unwrap();
    assert_eq!(sent.delivery, honeypot_core::MessageDelivery::NextTurn);
    stopped(2).await;
    release.notify_one();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    let sessions = http.sessions();
    let resumed: Vec<&SessionLog> = sessions.iter().filter(|s| s.resume.is_some()).collect();
    assert_eq!(resumed.len(), 2, "{sessions:?}");
    assert_eq!(resumed[0].resume.as_deref(), Some(sessions[0].id.as_str()));
    assert!(resumed[0].prompts[0].contains("Hurry up."));
    assert!(resumed[1].prompts[0].contains("found gold"));
    assert!(f.journal(&id).iter().any(|e| matches!(
        &e.event,
        ExecutionEvent::HumanMessageDelivered { message, .. } if *message == sent.id
    )));
    assert_eq!(registry.len(), 0);
}
