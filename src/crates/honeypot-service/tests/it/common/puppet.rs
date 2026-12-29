//! Agents played by the test: sessions that hold their turn open while the test calls the
//! engine's MCP server with their token, as a real harness would. Never a real LLM.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use honeypot_core::{HarnessKind, PlanStatus, PlanStep};
use honeypot_engine::{ENV_AGENT, ENV_MCP_URL, ENV_ROLE, JOB_ROLE};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, MidTurn, PermissionDecision, SessionSpec,
    TokenUsage, UserMessage,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::wait_for;

/// `honeypot_mcp::TOKEN_ENV_VAR` (the service does not depend on the MCP crate).
const TOKEN_ENV_VAR: &str = "HONEYPOT_MCP_TOKEN";
/// The [`Puppets`] name of the small jobs of the concierge.
pub const JOB: &str = "concierge-job";

/// One agent session: the test calls its tools and ends its turn.
#[derive(Clone)]
pub struct Puppet {
    /// Name of the agent definition.
    agent: String,
    url: String,
    token: String,
    /// Harness session it goes on with.
    #[allow(dead_code)] // not every test binary restarts the service
    pub resume: Option<String>,
    prompts: Arc<Mutex<Vec<String>>>,
    events: mpsc::UnboundedSender<HarnessEvent>,
    http: reqwest::Client,
}

impl Puppet {
    /// `tools/call`; returns `(is_error, text)`.
    pub async fn tool(&self, name: &str, arguments: Value) -> (bool, String) {
        let response = self.answer(name, arguments).await;
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: no text in {response}"))
            .to_owned();
        (response["result"]["isError"] == json!(true), text)
    }

    async fn answer(&self, name: &str, arguments: Value) -> Value {
        self.http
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
            .unwrap()
    }

    /// The texts of the answer: the result, then what HoneyPot joined to it.
    #[allow(dead_code)] // not every test binary reads them
    pub async fn blocks(&self, name: &str, arguments: Value) -> Vec<String> {
        let response = self.answer(name, arguments).await;
        let content = response["result"]["content"].as_array();
        let texts = content.into_iter().flatten();
        texts
            .filter_map(|block| block["text"].as_str().map(str::to_owned))
            .collect()
    }

    /// A call that must succeed; its JSON result.
    pub async fn ok(&self, name: &str, arguments: Value) -> Value {
        let (error, text) = self.tool(name, arguments).await;
        assert!(!error, "{name} failed: {text}");
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    }

    /// A call that must fail; its error text.
    #[allow(dead_code)] // not every test binary is refused something
    pub async fn refused(&self, name: &str, arguments: Value) -> String {
        let (error, text) = self.tool(name, arguments).await;
        assert!(error, "{name} should fail: {text}");
        text
    }

    /// Its harness says that it used `tool`, `count` times.
    #[allow(dead_code)] // not every test binary makes them work
    pub fn uses(&self, tool: &str, count: usize) {
        for n in 0..count {
            let _ = self.events.send(HarnessEvent::ToolCall {
                id: format!("{tool}-{n}"),
                name: tool.to_owned(),
                input: json!({}),
            });
        }
    }

    /// Its harness says that it used `tool` once per number of `calls`, each with its result.
    #[allow(dead_code)] // not every test binary makes them work
    pub fn works(&self, tool: &str, calls: std::ops::Range<usize>) {
        for n in calls {
            let id = format!("{tool}-done-{n}");
            let _ = self.events.send(HarnessEvent::ToolCall {
                id: id.clone(),
                name: tool.to_owned(),
                input: json!({}),
            });
            let _ = self.events.send(HarnessEvent::ToolResult {
                id,
                output: json!("ok"),
                is_error: false,
            });
        }
    }

    /// It starts a command, which ends with [`Puppet::ran`].
    #[allow(dead_code)] // not every test binary makes them work
    pub fn runs(&self, command: &str) {
        let _ = self.events.send(HarnessEvent::ToolCall {
            id: format!("bash-{command}"),
            name: "Bash".to_owned(),
            input: json!({ "command": command }),
        });
    }

    #[allow(dead_code)] // not every test binary makes them work
    pub fn ran(&self, command: &str) {
        let _ = self.events.send(HarnessEvent::ToolResult {
            id: format!("bash-{command}"),
            output: json!("ok"),
            is_error: false,
        });
    }

    /// It wrote the file, and its harness says so.
    pub fn writes(&self, path: &str) {
        let id = format!("write-{path}");
        let _ = self.events.send(HarnessEvent::ToolCall {
            id: id.clone(),
            name: "Write".to_owned(),
            input: json!({ "file_path": path, "content": "text" }),
        });
        let _ = self.events.send(HarnessEvent::ToolResult {
            id,
            output: json!("ok"),
            is_error: false,
        });
    }

    /// Its last words, and the end of its turn.
    pub fn answers(&self, text: &str) {
        let _ = self
            .events
            .send(HarnessEvent::Message { text: text.into() });
        let _ = self
            .events
            .send(HarnessEvent::TurnCompleted { usage: None });
    }

    /// Its harness stops on an error.
    #[allow(dead_code)] // not every test binary makes them fail
    pub fn fails(&self, message: &str) {
        let message = message.to_owned();
        let _ = self.events.send(HarnessEvent::Error { message });
    }

    /// The to-do list of its harness: `(title, status)`.
    #[allow(dead_code)] // not every test binary keeps one
    pub fn plan(&self, steps: &[(&str, PlanStatus)]) {
        let steps = steps
            .iter()
            .map(|(title, status)| PlanStep {
                result: None,
                title: (*title).to_owned(),
                status: *status,
            })
            .collect();
        let _ = self.events.send(HarnessEvent::Plan { steps });
    }

    pub fn end_turn(&self) {
        self.end_turn_with(None);
    }

    /// Its harness also says what the turn used.
    pub fn end_turn_with(&self, usage: Option<TokenUsage>) {
        let _ = self.events.send(HarnessEvent::Message {
            text: "Done.".into(),
        });
        let _ = self.events.send(HarnessEvent::TurnCompleted { usage });
    }

    pub fn prompts(&self) -> Vec<String> {
        self.prompts.lock().unwrap().clone()
    }
}

/// Registered *not bridged*: the sessions reach the tools over MCP.
#[derive(Clone, Default)]
pub struct Puppets {
    started: Arc<Mutex<Vec<Puppet>>>,
    /// The harness forgot its sessions: none can be resumed.
    lost: Arc<AtomicBool>,
    /// The harness takes nothing during a turn.
    queues: Arc<AtomicBool>,
}

impl Puppets {
    /// The `nth` session (0-based) of `agent`, once its first turn opened.
    pub async fn wait(&self, agent: &str, nth: usize) -> Puppet {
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

    /// The first session after the `skip` first ones that `is` recognises.
    #[allow(dead_code)] // not every test binary looks for one
    pub async fn find(&self, what: &str, skip: usize, is: impl Fn(&Puppet) -> bool) -> Puppet {
        wait_for(what, || async {
            let started = self.started.lock().unwrap();
            started.iter().skip(skip).find(|p| is(p)).cloned()
        })
        .await
    }

    #[allow(dead_code)] // not every test binary loses them
    pub fn lose_sessions(&self) {
        self.lost.store(true, Ordering::SeqCst);
    }

    /// From now on, a message waits for the end of the turn.
    #[allow(dead_code)] // not every test binary needs it
    pub fn queue_messages(&self) {
        self.queues.store(true, Ordering::SeqCst);
    }

    /// What every session was sent so far.
    pub fn all_prompts(&self) -> Vec<String> {
        let started = self.started.lock().unwrap();
        started.iter().flat_map(Puppet::prompts).collect()
    }

    /// How many sessions `agent` opened so far.
    #[allow(dead_code)] // not every test binary counts
    pub fn count(&self, agent: &str) -> usize {
        let started = self.started.lock().unwrap();
        started.iter().filter(|p| p.agent == agent).count()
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
        // A small job has no tool to call.
        let job = spec.env.get(ENV_ROLE).is_some_and(|role| role == JOB_ROLE);
        let tools = |name: &str| if job { Ok(String::new()) } else { env(name) };
        if spec.resume.is_some() && self.lost.load(Ordering::SeqCst) {
            return Err(HarnessError::Script("no such conversation".into()));
        }
        let (tx, rx) = mpsc::unbounded_channel();
        Ok(Box::new(PuppetSession {
            puppet: Puppet {
                agent: if job { JOB.to_owned() } else { env(ENV_AGENT)? },
                url: tools(ENV_MCP_URL)?,
                token: tools(TOKEN_ENV_VAR)?,
                resume: spec.resume.clone(),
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

    fn accepts_images(&self) -> bool {
        true
    }

    fn mid_turn(&self) -> MidTurn {
        match self.registry.queues.load(Ordering::SeqCst) {
            true => MidTurn::Queue,
            false => MidTurn::Deliver,
        }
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
