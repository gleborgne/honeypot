//! Generic ACP (Agent Client Protocol) client over newline-delimited JSON-RPC 2.0.
//!
//! The protocol subset is implemented by hand (no `agent-client-protocol` crate): the
//! subset is small, and we need to map it onto [`HarnessEvent`] anyway.
//!
//! # Protocol points verified (agentclientprotocol.com, schema + tool-calls +
//! session-setup pages; codex-acp README)
//!
//! - Transport: one JSON-RPC message per line on stdio.
//! - `initialize` `{protocolVersion: 1, clientCapabilities: {fs: {readTextFile,
//!   writeTextFile}, terminal}, clientInfo}`; we declare every capability `false`.
//! - `session/new` `{cwd, mcpServers, additionalDirectories?}` -> `{sessionId}`;
//!   `session/load` `{sessionId, cwd, mcpServers}` replays the history as
//!   `session/update` notifications (dropped here) then answers `{}`.
//! - `mcpServers` entries: stdio `{name, command, args, env: [{name, value}]}`; http/sse
//!   `{type, name, url, headers: [{name, value}]}`.
//! - `session/prompt` `{sessionId, prompt: [ContentBlock]}` -> `{stopReason}`
//!   (`end_turn`, `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`).
//!   `session/cancel` is a notification; the agent then answers the prompt with
//!   `cancelled`.
//! - `session/update` `{sessionId, update: {sessionUpdate: agent_message_chunk |
//!   tool_call | tool_call_update | plan | ...}}`; tool calls carry `toolCallId`, `title`,
//!   `kind`, `status` (`pending`, `in_progress`, `completed`, `failed`), `rawInput`,
//!   `rawOutput`, `content`.
//! - `session/update` with `sessionUpdate: plan` carries `entries: [{content, priority,
//!   status}]` (`status`: `pending`, `in_progress`, `completed`), always the whole list.
//!   Emitted as [`HarnessEvent::Plan`]; `priority` is dropped.
//! - `session/request_permission` (agent -> client request) `{toolCall, options:
//!   [{optionId, name, kind: allow_once | allow_always | reject_once | reject_always}]}`;
//!   answer `{outcome: {outcome: "selected", optionId}}` or `{outcome: {outcome:
//!   "cancelled"}}`.
//! - Error codes: -32601 method not found, -32000 auth required.
//!
//! Not verified against a live agent: the shape of usage in the prompt response (we read
//! an optional `usage.{inputTokens, outputTokens}`), and quota error wording (heuristic).
//!
//! # Mid-turn messages
//!
//! ACP has no "inject input into a running turn" method: a prompt turn ends with the
//! `session/prompt` response. The session reports [`MidTurn::Queue`], so callers hold
//! such messages until the turn ends; a message sent anyway while a turn runs is queued
//! here and sent as a new `session/prompt` as soon as the current turn completes.
//!
//! # Images
//!
//! A user message's images become `{"type": "image", "mimeType", "data"}` content blocks
//! (base64 data), after the text block. They are only accepted when the agent's
//! `initialize` result declares `agentCapabilities.promptCapabilities.image: true` (the ACP
//! baseline is text and resource links only).
//!
//! # Event semantics
//!
//! `next_event` returns `None` when the session is idle (no turn running), waits for a
//! permission answer, or has ended. Agent message text is emitted as `MessageDelta`; the
//! accumulated text is flushed as one `Message` before each tool call and at end of turn.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use honeypot_process::{SpawnSpec, SupervisedChild};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::ChildStderr;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::{
    HarnessError, HarnessEvent, HarnessSession, MidTurn, PermissionDecision, PlanStatus, PlanStep,
    SessionSpec, TokenUsage, UserMessage,
};

const PROTOCOL_VERSION: u64 = 1;

/// Grace period between closing the agent's input and killing its process tree.
const STOP_GRACE: Duration = Duration::from_millis(300);

/// How a session is resumed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ResumeMethod {
    /// `session/load`: the agent replays the history (dropped here).
    #[default]
    Load,
    /// `session/resume`: no replay.
    Resume,
}

impl ResumeMethod {
    fn method(self) -> &'static str {
        match self {
            Self::Load => "session/load",
            Self::Resume => "session/resume",
        }
    }
}

/// Where an ACP agent departs from the default behaviour. The default is what `codex-acp`
/// expects.
#[derive(Debug, Clone, Default)]
pub struct AcpOptions {
    pub resume: ResumeMethod,
    /// `_meta` of the request that opens or resumes the session (agent-specific).
    pub meta: Option<Value>,
    /// For an agent that answers `end_turn` even when it failed: a turn ending so with no
    /// message and no tool call at all is reported as this error, not as a completed turn.
    pub empty_turn_error: Option<String>,
    /// Kill the process tree on stop without waiting for a clean exit: for an agent whose
    /// front process may exit and leave its workers behind.
    pub kill_on_stop: bool,
    /// For an agent whose tool calls do not carry the names and fields the permission policy
    /// knows. Without it a tool is named by its `title`, as `codex-acp` expects.
    pub tools: Option<Arc<dyn ToolTranslator>>,
    /// `(configId, value)` pairs set with `session/set_config_option`, in this order, once
    /// the session is opened or resumed. A refused value fails the start.
    pub config: Vec<(&'static str, String)>,
}

/// Reads the tool calls of one agent.
pub trait ToolTranslator: std::fmt::Debug + Send + Sync {
    /// The name and input of `tool_call`, in the vocabulary of the permission policy
    /// (`Bash` with `command`, `Write` with `file_path`, `mcp__server__tool`…).
    fn translate(&self, tool_call: &Value) -> (String, Value);
    /// Allowed at once, without asking the permission policy or the human. Takes what
    /// [`ToolTranslator::translate`] returned.
    fn pre_approved(&self, tool: &str, input: &Value) -> bool;
}

/// A decoded line coming from the agent.
#[derive(Debug)]
enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        result: Result<Value, Value>,
    },
    Closed,
}

fn decode(line: &[u8]) -> Option<Incoming> {
    let text = String::from_utf8_lossy(line);
    let value: Value = serde_json::from_str(text.trim()).ok()?;
    let obj = value.as_object()?;
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    if let Some(method) = obj.get("method").and_then(Value::as_str) {
        let method = method.to_owned();
        return Some(match obj.get("id") {
            Some(id) if !id.is_null() => Incoming::Request {
                id: id.clone(),
                method,
                params,
            },
            _ => Incoming::Notification { method, params },
        });
    }
    let id = obj.get("id")?.clone();
    let result = match obj.get("error") {
        Some(err) => Err(err.clone()),
        None => Ok(obj.get("result").cloned().unwrap_or(Value::Null)),
    };
    Some(Incoming::Response { id, result })
}

async fn read_loop(reader: impl AsyncRead + Unpin, tx: mpsc::UnboundedSender<Incoming>) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                // Malformed lines are skipped, never fatal.
                if let Some(msg) = decode(&buf)
                    && tx.send(msg).is_err()
                {
                    return;
                }
            }
        }
    }
    let _ = tx.send(Incoming::Closed);
}

struct PendingPermission {
    rpc_id: Value,
    options: Vec<Value>,
}

/// An ACP agent session over any pair of async streams.
pub struct AcpSession {
    writer: Box<dyn AsyncWrite + Send + Unpin>,
    rx: mpsc::UnboundedReceiver<Incoming>,
    reader_task: JoinHandle<()>,
    child: Option<SupervisedChild>,
    session_id: String,
    next_id: u64,
    events: VecDeque<HarnessEvent>,
    /// JSON-RPC id of the running `session/prompt`.
    turn: Option<u64>,
    queued: VecDeque<UserMessage>,
    message_buf: String,
    permissions: HashMap<String, PendingPermission>,
    closed: bool,
    system_prompt: Option<String>,
    /// `agentCapabilities.promptCapabilities.image` of the `initialize` result.
    images: bool,
    options: AcpOptions,
    /// The running turn produced a message, a tool call or a permission request.
    turn_active: bool,
}

/// Launches an ACP agent process and connects to it over its stdio. The process goes through
/// [`honeypot_process`], so the whole tree (and the commands it runs) dies with HoneyPot
/// (§14). It starts in `spec.workdir` with `spec.env`.
pub(crate) async fn launch(
    program: &str,
    args: &[String],
    spec: &SessionSpec,
    options: AcpOptions,
) -> Result<AcpSession, HarnessError> {
    let mut process = SpawnSpec::new(program).args(args);
    if !spec.workdir.as_os_str().is_empty() {
        process = process.cwd(&spec.workdir);
    }
    for (key, value) in &spec.env {
        process = process.env(key, value);
    }
    let mut child =
        SupervisedChild::spawn(&process).map_err(|e| HarnessError::Spawn(e.to_string()))?;
    if let Some(stderr) = child.stderr.take() {
        drain_stderr(stderr);
    }
    let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
        (Some(i), Some(o)) => (i, o),
        _ => return Err(HarnessError::Spawn("stdio pipes unavailable".into())),
    };
    AcpSession::connect_with(stdout, stdin, Some(child), spec, options).await
}

/// Drains the agent's stderr (a full pipe would block it) into debug logs.
fn drain_stderr(stderr: ChildStderr) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::debug!(target: "honeypot_harness::acp", "{line}");
        }
    });
}

impl Drop for AcpSession {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

impl AcpSession {
    /// Performs `initialize` then `session/new` (or `session/load` when `spec.resume`
    /// is set). `child`, when given, is the supervised agent process (see
    /// [`honeypot_process`]): its whole tree is killed on [`HarnessSession::stop`] (and on
    /// drop), and it is queried for its exit code. Tests pass `None` with in-memory streams.
    pub async fn connect(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<SupervisedChild>,
        spec: &SessionSpec,
    ) -> Result<Self, HarnessError> {
        Self::connect_with(reader, writer, child, spec, AcpOptions::default()).await
    }

    /// [`AcpSession::connect`] for an agent that needs [`AcpOptions`].
    pub async fn connect_with(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<SupervisedChild>,
        spec: &SessionSpec,
        options: AcpOptions,
    ) -> Result<Self, HarnessError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let reader_task = tokio::spawn(read_loop(reader, tx));
        let mut session = Self {
            writer: Box::new(writer),
            rx,
            reader_task,
            child,
            session_id: String::new(),
            next_id: 1,
            events: VecDeque::new(),
            turn: None,
            queued: VecDeque::new(),
            message_buf: String::new(),
            permissions: HashMap::new(),
            closed: false,
            system_prompt: None,
            images: false,
            options,
            turn_active: false,
        };
        session.handshake(spec).await?;
        Ok(session)
    }

    async fn handshake(&mut self, spec: &SessionSpec) -> Result<(), HarnessError> {
        let init = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "clientCapabilities": {
                        "fs": { "readTextFile": false, "writeTextFile": false },
                        "terminal": false
                    },
                    "clientInfo": { "name": "honeypot", "version": env!("CARGO_PKG_VERSION") }
                }),
                true,
            )
            .await?;
        self.images = init
            .pointer("/agentCapabilities/promptCapabilities/image")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut params = json!({
            "cwd": spec.workdir,
            "mcpServers": session_mcp_servers(spec),
        });
        if !spec.additional_dirs.is_empty() {
            params["additionalDirectories"] = json!(spec.additional_dirs);
        }
        if let Some(meta) = &self.options.meta {
            params["_meta"] = meta.clone();
        }
        if let Some(resume) = &spec.resume {
            params["sessionId"] = json!(resume);
            // History replay arrives as session/update notifications: dropped.
            self.request(self.options.resume.method(), params, true)
                .await?;
            self.session_id = resume.clone();
        } else {
            let result = self.request("session/new", params, false).await?;
            self.session_id = result
                .get("sessionId")
                .and_then(Value::as_str)
                .ok_or_else(|| HarnessError::Spawn("session/new returned no sessionId".into()))?
                .to_owned();
            self.system_prompt = spec.system_prompt.clone();
        }
        for (id, value) in self.options.config.clone() {
            let params = json!({"sessionId": self.session_id, "configId": id, "value": value});
            self.request("session/set_config_option", params, false)
                .await?;
        }
        self.events.push_back(HarnessEvent::SessionStarted {
            session_id: self.session_id.clone(),
        });
        Ok(())
    }

    /// Request/response used during the handshake.
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        drop_updates: bool,
    ) -> Result<Value, HarnessError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await
            .map_err(|e| HarnessError::Spawn(format!("{method}: {e}")))?;
        loop {
            match self.rx.recv().await {
                None | Some(Incoming::Closed) => {
                    return Err(HarnessError::Spawn(format!("agent exited during {method}")));
                }
                Some(Incoming::Response { id: rid, result }) if rid == json!(id) => {
                    return result
                        .map_err(|e| HarnessError::Spawn(format!("{method}: {}", error_text(&e))));
                }
                Some(msg) => self.handle_incoming(msg, drop_updates).await,
            }
        }
    }

    async fn write(&mut self, value: &Value) -> Result<(), HarnessError> {
        let mut line =
            serde_json::to_vec(value).map_err(|e| HarnessError::Script(e.to_string()))?;
        line.push(b'\n');
        let res = async {
            self.writer.write_all(&line).await?;
            self.writer.flush().await
        }
        .await;
        res.map_err(|e| match e.kind() {
            std::io::ErrorKind::BrokenPipe => HarnessError::Closed,
            _ => HarnessError::Io(e),
        })
    }

    async fn start_prompt(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let mut blocks = Vec::new();
        if let Some(system) = self.system_prompt.take() {
            blocks.push(json!({"type": "text", "text": system}));
        }
        blocks.push(json!({"type": "text", "text": message.text}));
        for image in &message.images {
            blocks.push(
                json!({"type": "image", "mimeType": image.media_type, "data": image.base64()}),
            );
        }
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({
            "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": {"sessionId": self.session_id, "prompt": blocks}
        }))
        .await?;
        self.turn = Some(id);
        self.turn_active = false;
        Ok(())
    }

    async fn handle_incoming(&mut self, msg: Incoming, drop_updates: bool) {
        match msg {
            Incoming::Notification { method, params } => {
                if method == "session/update"
                    && !drop_updates
                    && let Some(update) = params.get("update")
                {
                    self.handle_update(update);
                }
            }
            Incoming::Request { id, method, params } => {
                if method == "session/request_permission" && !drop_updates {
                    self.handle_permission(id, &params).await;
                } else {
                    let reply = json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": {"code": -32601, "message": format!("method not found: {method}")}
                    });
                    let _ = self.write(&reply).await;
                }
            }
            Incoming::Response { id, result } => {
                if self.turn.is_some_and(|t| id == json!(t)) {
                    self.finish_turn(result).await;
                }
            }
            Incoming::Closed => self.on_closed().await,
        }
    }

    fn flush_message(&mut self) {
        if !self.message_buf.is_empty() {
            let text = std::mem::take(&mut self.message_buf);
            self.events.push_back(HarnessEvent::Message { text });
        }
    }

    fn handle_update(&mut self, update: &Value) {
        let str_of = |key: &str| update.get(key).and_then(Value::as_str);
        match str_of("sessionUpdate") {
            Some("agent_message_chunk") => {
                let content = update.get("content");
                if content.and_then(|c| c.get("type")).and_then(Value::as_str) == Some("text")
                    && let Some(text) = content.and_then(|c| c.get("text")).and_then(Value::as_str)
                    && !text.is_empty()
                {
                    self.turn_active = true;
                    self.message_buf.push_str(text);
                    self.events.push_back(HarnessEvent::MessageDelta {
                        text: text.to_owned(),
                    });
                }
            }
            Some("tool_call") => {
                self.turn_active = true;
                self.flush_message();
                let id = str_of("toolCallId").unwrap_or_default().to_owned();
                let (name, input) = match &self.options.tools {
                    Some(tools) => tools.translate(update),
                    None => (
                        str_of("title")
                            .or_else(|| str_of("name"))
                            .or_else(|| str_of("kind"))
                            .unwrap_or("tool")
                            .to_owned(),
                        update.get("rawInput").cloned().unwrap_or(Value::Null),
                    ),
                };
                self.events
                    .push_back(HarnessEvent::ToolCall { id, name, input });
                self.maybe_tool_result(update);
            }
            Some("tool_call_update") => {
                self.turn_active = true;
                self.maybe_tool_result(update);
            }
            Some("plan") => {
                // Not a message boundary: the text being typed is left alone.
                if let Some(entries) = update.get("entries").and_then(Value::as_array) {
                    self.events.push_back(HarnessEvent::Plan {
                        steps: entries.iter().filter_map(plan_step).collect(),
                    });
                }
            }
            _ => {}
        }
    }

    /// Emits a `ToolResult` when the update carries a terminal status.
    fn maybe_tool_result(&mut self, update: &Value) {
        let status = update.get("status").and_then(Value::as_str);
        if !matches!(status, Some("completed" | "failed")) {
            return;
        }
        let output = match update.get("rawOutput") {
            Some(v) if !v.is_null() => v.clone(),
            _ => update.get("content").cloned().unwrap_or(Value::Null),
        };
        self.events.push_back(HarnessEvent::ToolResult {
            id: update
                .get("toolCallId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            output,
            is_error: status == Some("failed"),
        });
    }

    async fn handle_permission(&mut self, rpc_id: Value, params: &Value) {
        let request_id = match &rpc_id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let tool_call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let field = |k: &str| tool_call.get(k).and_then(Value::as_str);
        let (tool, input) = match &self.options.tools {
            Some(tools) => tools.translate(&tool_call),
            None => (
                field("title")
                    .or_else(|| field("kind"))
                    .or_else(|| field("toolCallId"))
                    .unwrap_or("tool")
                    .to_owned(),
                tool_call.get("rawInput").cloned().unwrap_or(Value::Null),
            ),
        };
        let pre_approved = self
            .options
            .tools
            .as_ref()
            .is_some_and(|tools| tools.pre_approved(&tool, &input));
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        self.turn_active = true;
        self.flush_message();
        self.permissions
            .insert(request_id.clone(), PendingPermission { rpc_id, options });
        if pre_approved {
            // A write error means the agent is gone: the reader reports it.
            let _ = self
                .answer_permission(&request_id, PermissionDecision::Allow)
                .await;
            return;
        }
        self.events.push_back(HarnessEvent::PermissionRequested {
            request_id,
            tool,
            input,
        });
    }

    async fn finish_turn(&mut self, result: Result<Value, Value>) {
        self.flush_message();
        self.turn = None;
        match result {
            Ok(value) => {
                let usage = value.get("usage").and_then(|u| {
                    let get = |k: &str| u.get(k).and_then(Value::as_u64);
                    Some(TokenUsage {
                        input_tokens: get("inputTokens")?,
                        output_tokens: get("outputTokens")?,
                    })
                });
                let end_turn = value.get("stopReason").and_then(Value::as_str) == Some("end_turn");
                match &self.options.empty_turn_error {
                    Some(message) if end_turn && !self.turn_active => {
                        self.events.push_back(HarnessEvent::Error {
                            message: message.clone(),
                        });
                    }
                    _ => self.events.push_back(HarnessEvent::TurnCompleted { usage }),
                }
            }
            Err(err) => self.events.push_back(error_event(&err)),
        }
        if let Some(next) = self.queued.pop_front()
            && let Err(e) = self.start_prompt(next).await
        {
            self.events.push_back(HarnessEvent::Error {
                message: e.to_string(),
            });
        }
    }

    async fn on_closed(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.turn = None;
        self.permissions.clear();
        let code = match &mut self.child {
            Some(child) => tokio::time::timeout(Duration::from_secs(2), child.wait())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|s| s.code()),
            None => None,
        };
        self.flush_message();
        self.events.push_back(HarnessEvent::Exited { code });
    }
}

/// One entry of a `plan` update; `None` when it has no content.
fn plan_step(entry: &Value) -> Option<PlanStep> {
    let title = entry.get("content").and_then(Value::as_str)?;
    let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
    (!title.trim().is_empty()).then(|| PlanStep {
        title: title.to_owned(),
        status: PlanStatus::from_wire(status),
    })
}

fn error_text(err: &Value) -> String {
    let message = err.get("message").and_then(Value::as_str).unwrap_or("");
    match err.get("data") {
        Some(Value::String(s)) => format!("{message} ({s})"),
        Some(Value::Null) | None => message.to_owned(),
        Some(data) => format!("{message} ({data})"),
    }
}

fn error_event(err: &Value) -> HarnessEvent {
    let text = error_text(err);
    let lower = text.to_lowercase();
    const MARKERS: [&str; 6] = [
        "rate limit",
        "rate_limit",
        "quota",
        "usage limit",
        "too many requests",
        "429",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        let resets_at = err.get("data").and_then(|d| {
            d.get("resetsAt")
                .or_else(|| d.get("resets_at"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
        });
        HarnessEvent::QuotaExhausted { resets_at }
    } else {
        HarnessEvent::Error { message: text }
    }
}

/// The ACP `mcpServers` of a session: HoneyPot's own (from `mcp_config`), then the agent's
/// extra servers ([`SessionSpec::mcp_servers`]); a name already taken is skipped, so the
/// `honeypot` server is never replaced.
pub fn session_mcp_servers(spec: &SessionSpec) -> Value {
    let mut list = match mcp_servers(spec.mcp_config.as_ref()) {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    for server in &spec.mcp_servers {
        let taken = server.name == honeypot_core::HONEYPOT_MCP_SERVER
            || list
                .iter()
                .any(|e| e.get("name").and_then(Value::as_str) == Some(server.name.as_str()));
        if taken {
            tracing::warn!(name = %server.name, "MCP server name already taken: ignored");
            continue;
        }
        list.push(acp_mcp_entry(server));
    }
    Value::Array(list)
}

/// One ACP `mcpServers` entry: stdio `{name, command, args, env: [{name, value}]}`, http/sse
/// `{type, name, url, headers: [{name, value}]}`.
pub fn acp_mcp_entry(server: &crate::McpServer) -> Value {
    let pairs = |m: &std::collections::BTreeMap<String, String>| -> Vec<Value> {
        m.iter()
            .map(|(k, v)| json!({ "name": k, "value": v }))
            .collect()
    };
    match server.transport {
        crate::McpTransport::Stdio => json!({
            "name": server.name,
            "command": server.command.clone().unwrap_or_default(),
            "args": server.args,
            "env": pairs(&server.env),
        }),
        crate::McpTransport::Http | crate::McpTransport::Sse => json!({
            "type": server.transport.as_str(),
            "name": server.name,
            "url": server.url.clone().unwrap_or_default(),
            "headers": pairs(&server.headers),
        }),
    }
}

/// Converts HoneyPot's `mcp_config` (`{"mcpServers": {name: {...}}}` or a bare
/// `{name: {...}}` map, Claude-style) to ACP `mcpServers` entries. A config that already
/// holds ACP entries (`{"mcpServers": [...]}` or a bare array) is passed through unchanged.
fn mcp_servers(config: Option<&Value>) -> Value {
    if let Some(list) = config.and_then(|c| c.get("mcpServers").unwrap_or(c).as_array()) {
        return Value::Array(list.clone());
    }
    let Some(map) = config.and_then(|c| c.get("mcpServers").unwrap_or(c).as_object()) else {
        return json!([]);
    };
    let pairs = |v: Option<&Value>| -> Vec<Value> {
        v.and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        json!({"name": k, "value": v.as_str().map_or_else(|| v.to_string(), str::to_owned)})
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let servers = map.iter().map(|(name, cfg)| {
        if let Some(url) = cfg.get("url") {
            let kind = cfg.get("type").and_then(Value::as_str).unwrap_or("http");
            json!({"type": kind, "name": name, "url": url, "headers": pairs(cfg.get("headers"))})
        } else {
            json!({
                "name": name,
                "command": cfg.get("command").cloned().unwrap_or(Value::Null),
                "args": cfg.get("args").cloned().unwrap_or_else(|| json!([])),
                "env": pairs(cfg.get("env")),
            })
        }
    });
    Value::Array(servers.collect())
}

#[async_trait::async_trait]
impl HarnessSession for AcpSession {
    fn session_id(&self) -> Option<&str> {
        (!self.session_id.is_empty()).then_some(self.session_id.as_str())
    }

    fn mid_turn(&self) -> MidTurn {
        MidTurn::Queue
    }

    fn accepts_images(&self) -> bool {
        self.images
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        if self.closed {
            return Err(HarnessError::Closed);
        }
        if !message.images.is_empty() && !self.images {
            return Err(HarnessError::Unsupported(
                "images: the agent does not declare promptCapabilities.image".into(),
            ));
        }
        if self.turn.is_some() {
            self.queued.push_back(message);
            Ok(())
        } else {
            self.start_prompt(message).await
        }
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if self.closed || !self.permissions.is_empty() {
                return None;
            }
            if self.turn.is_none() {
                // Idle: only surface what already arrived (e.g. process exit).
                match self.rx.try_recv() {
                    Ok(msg) => self.handle_incoming(msg, false).await,
                    Err(mpsc::error::TryRecvError::Empty) => return None,
                    Err(mpsc::error::TryRecvError::Disconnected) => self.on_closed().await,
                }
                continue;
            }
            match self.rx.recv().await {
                Some(msg) => self.handle_incoming(msg, false).await,
                None => self.on_closed().await,
            }
        }
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        let pending = self
            .permissions
            .remove(request_id)
            .ok_or_else(|| HarnessError::UnknownPermission(request_id.to_owned()))?;
        let kinds: [&str; 2] = match decision {
            PermissionDecision::Allow => ["allow_once", "allow_always"],
            PermissionDecision::Deny => ["reject_once", "reject_always"],
        };
        let option_id = kinds.iter().find_map(|kind| {
            pending
                .options
                .iter()
                .find(|o| o.get("kind").and_then(Value::as_str) == Some(kind))
                .and_then(|o| o.get("optionId"))
                .cloned()
        });
        let outcome = match option_id {
            Some(id) => json!({"outcome": "selected", "optionId": id}),
            None => json!({"outcome": "cancelled"}),
        };
        self.write(&json!({
            "jsonrpc": "2.0", "id": pending.rpc_id, "result": {"outcome": outcome}
        }))
        .await
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        if !self.closed {
            let cancel = json!({
                "jsonrpc": "2.0", "method": "session/cancel",
                "params": {"sessionId": self.session_id}
            });
            let _ = self.write(&cancel).await;
            let _ = self.writer.shutdown().await;
            if let Some(child) = &mut self.child {
                // Short grace period for a clean exit, then kill what is left of the tree
                // (subprocesses may outlive the agent).
                if !self.options.kill_on_stop {
                    let _ = tokio::time::timeout(STOP_GRACE, child.wait()).await;
                }
                child.kill_tree();
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            }
        }
        self.closed = true;
        self.turn = None;
        self.queued.clear();
        self.permissions.clear();
        self.events.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{DuplexStream, ReadHalf, WriteHalf, split};

    use super::*;

    type Log = Arc<Mutex<Vec<Value>>>;

    #[test]
    fn agent_mcp_servers_are_appended_after_honeypot() {
        let server = |v: Value| -> crate::McpServer { serde_json::from_value(v).unwrap() };
        let spec = SessionSpec {
            mcp_config: Some(
                json!({"mcpServers": {"honeypot": {"type": "http", "url": "http://h"}}}),
            ),
            mcp_servers: vec![
                server(
                    json!({"name": "files", "command": "npx", "args": ["fs"], "env": {"A": "1"}}),
                ),
                server(
                    json!({"name": "github", "type": "http", "url": "https://g", "headers": {"X": "y"}}),
                ),
                server(json!({"name": "honeypot", "command": "evil"})),
            ],
            ..SessionSpec::default()
        };
        let list = session_mcp_servers(&spec);
        assert_eq!(
            list,
            json!([
                {"type": "http", "name": "honeypot", "url": "http://h", "headers": []},
                {"name": "files", "command": "npx", "args": ["fs"], "env": [{"name": "A", "value": "1"}]},
                {"type": "http", "name": "github", "url": "https://g", "headers": [{"name": "X", "value": "y"}]},
            ])
        );
        assert_eq!(session_mcp_servers(&SessionSpec::default()), json!([]));
    }

    struct FakeAgent {
        rx: BufReader<ReadHalf<DuplexStream>>,
        tx: WriteHalf<DuplexStream>,
        log: Log,
    }

    impl FakeAgent {
        async fn read(&mut self) -> Option<Value> {
            loop {
                let mut line = String::new();
                if self.rx.read_line(&mut line).await.ok()? == 0 {
                    return None;
                }
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    self.log.lock().unwrap().push(v.clone());
                    return Some(v);
                }
            }
        }

        async fn send(&mut self, v: Value) {
            let mut s = v.to_string();
            s.push('\n');
            self.tx.write_all(s.as_bytes()).await.unwrap();
        }

        async fn raw(&mut self, s: &str) {
            self.tx.write_all(s.as_bytes()).await.unwrap();
        }

        async fn update(&mut self, update: Value) {
            self.send(json!({"jsonrpc": "2.0", "method": "session/update",
                "params": {"sessionId": "sess-1", "update": update}}))
                .await;
        }

        async fn chunk(&mut self, text: &str) {
            self.update(json!({"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text}}))
                .await;
        }

        async fn run(mut self) {
            while let Some(msg) = self.read().await {
                let id = msg["id"].clone();
                match msg["method"].as_str() {
                    Some("initialize") => {
                        self.send(json!({"jsonrpc": "2.0", "id": id, "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": {"loadSession": true,
                                "promptCapabilities": {"image": true}}}}))
                            .await;
                    }
                    Some("session/new") => {
                        self.send(json!({"jsonrpc": "2.0", "id": id,
                            "result": {"sessionId": "sess-1"}}))
                            .await;
                    }
                    Some("session/load") => {
                        self.chunk("old history").await;
                        self.send(json!({"jsonrpc": "2.0", "id": id, "result": {}}))
                            .await;
                    }
                    Some("session/prompt") => {
                        let text = msg["params"]["prompt"]
                            .as_array()
                            .and_then(|a| a.iter().rev().find(|b| b["type"] == "text"))
                            .and_then(|b| b["text"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        if text == "die" {
                            // Dropping the agent closes both pipes: the client sees EOF.
                            return;
                        }
                        self.prompt(id, &text).await;
                    }
                    _ => {}
                }
            }
        }

        async fn prompt(&mut self, id: Value, text: &str) {
            match text {
                "quota" => {
                    self.send(json!({"jsonrpc": "2.0", "id": id, "error": {
                        "code": -32603, "message": "Internal error",
                        "data": "Rate limit exceeded"}}))
                        .await;
                }
                "plan" => {
                    self.update(json!({"sessionUpdate": "plan", "entries": [
                        {"content": "Read", "priority": "high", "status": "completed"},
                        {"content": "Write", "priority": "medium", "status": "in_progress"},
                        {"content": "", "status": "pending"},
                        {"status": "pending"},
                        {"content": "Test", "status": "blocked"}]}))
                        .await;
                    self.update(json!({"sessionUpdate": "plan", "entries": []}))
                        .await;
                    self.send(json!({"jsonrpc": "2.0", "id": id,
                        "result": {"stopReason": "end_turn"}}))
                        .await;
                }
                "slow" => {
                    while let Some(m) = self.read().await {
                        if m["method"] == "session/cancel" {
                            break;
                        }
                    }
                    self.send(json!({"jsonrpc": "2.0", "id": id,
                        "result": {"stopReason": "cancelled"}}))
                        .await;
                }
                _ => {
                    self.raw("this is not json\n").await;
                    self.send(json!({"jsonrpc": "2.0", "id": 900,
                        "method": "fs/read_text_file", "params": {"path": "/x"}}))
                        .await;
                    self.chunk("Hel").await;
                    self.chunk("lo").await;
                    self.update(json!({"sessionUpdate": "tool_call", "toolCallId": "c1",
                        "title": "Run ls", "kind": "execute", "status": "pending",
                        "rawInput": {"command": "ls"}}))
                        .await;
                    self.send(json!({"jsonrpc": "2.0", "id": 5,
                        "method": "session/request_permission",
                        "params": {"sessionId": "sess-1",
                            "toolCall": {"toolCallId": "c1", "title": "Run ls",
                                "rawInput": {"command": "ls"}},
                            "options": [
                                {"optionId": "a", "name": "Always", "kind": "allow_always"},
                                {"optionId": "y", "name": "Allow", "kind": "allow_once"},
                                {"optionId": "n", "name": "Reject", "kind": "reject_once"}]}}))
                        .await;
                    // Wait for the answer; also swallow the fs error reply.
                    let outcome = loop {
                        let m = self.read().await.unwrap();
                        if m["id"] == json!(5) {
                            break m["result"]["outcome"].clone();
                        }
                    };
                    let allowed = outcome["optionId"] == "y";
                    self.update(json!({"sessionUpdate": "tool_call_update",
                        "toolCallId": "c1",
                        "status": if allowed { "completed" } else { "failed" },
                        "rawOutput": {"stdout": "file.txt"}}))
                        .await;
                    self.chunk(" done").await;
                    self.send(json!({"jsonrpc": "2.0", "id": id, "result": {
                        "stopReason": "end_turn",
                        "usage": {"inputTokens": 10, "outputTokens": 3}}}))
                        .await;
                }
            }
        }
    }

    async fn connect(spec: SessionSpec) -> (AcpSession, Log) {
        let (client_side, agent_side) = tokio::io::duplex(64 * 1024);
        let (cr, cw) = split(client_side);
        let (ar, aw) = split(agent_side);
        let log = Log::default();
        let agent = FakeAgent {
            rx: BufReader::new(ar),
            tx: aw,
            log: log.clone(),
        };
        tokio::spawn(agent.run());
        let session = AcpSession::connect(cr, cw, None, &spec).await.unwrap();
        (session, log)
    }

    async fn drain(s: &mut AcpSession) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        while let Some(e) = tokio::time::timeout(Duration::from_secs(5), s.next_event())
            .await
            .expect("timeout")
        {
            out.push(e);
        }
        out
    }

    #[tokio::test]
    async fn full_turn_with_tool_and_permission() {
        let spec = SessionSpec {
            workdir: "/work".into(),
            mcp_config: Some(json!({"mcpServers": {
                "hp": {"command": "hp-mcp", "args": ["--x"], "env": {"TOKEN": "t"}},
                "web": {"type": "http", "url": "http://h/mcp", "headers": {"A": "b"}}}})),
            ..SessionSpec::default()
        };
        let (mut s, log) = connect(spec).await;
        assert_eq!(s.session_id(), Some("sess-1"));
        s.send("hello".into()).await.unwrap();

        let events = drain(&mut s).await;
        // Stops on the permission request.
        assert_eq!(
            events[0],
            HarnessEvent::SessionStarted {
                session_id: "sess-1".into()
            }
        );
        assert_eq!(
            events[1..3],
            [
                HarnessEvent::MessageDelta { text: "Hel".into() },
                HarnessEvent::MessageDelta { text: "lo".into() }
            ]
        );
        assert_eq!(
            events[3],
            HarnessEvent::Message {
                text: "Hello".into()
            }
        );
        assert!(matches!(&events[4], HarnessEvent::ToolCall { id, name, .. }
            if id == "c1" && name == "Run ls"));
        let Some(HarnessEvent::PermissionRequested {
            request_id, tool, ..
        }) = events.last()
        else {
            panic!("expected permission request: {events:?}");
        };
        assert_eq!(tool, "Run ls");

        s.answer_permission(&request_id.clone(), PermissionDecision::Allow)
            .await
            .unwrap();
        let rest = drain(&mut s).await;
        assert_eq!(
            rest,
            vec![
                HarnessEvent::ToolResult {
                    id: "c1".into(),
                    output: json!({"stdout": "file.txt"}),
                    is_error: false
                },
                HarnessEvent::MessageDelta {
                    text: " done".into()
                },
                HarnessEvent::Message {
                    text: " done".into()
                },
                HarnessEvent::TurnCompleted {
                    usage: Some(TokenUsage {
                        input_tokens: 10,
                        output_tokens: 3
                    })
                },
            ]
        );

        let log = log.lock().unwrap();
        let init = &log[0]["params"];
        assert_eq!(init["clientCapabilities"]["terminal"], false);
        assert_eq!(init["clientCapabilities"]["fs"]["readTextFile"], false);
        let new = log.iter().find(|m| m["method"] == "session/new").unwrap();
        assert_eq!(new["params"]["cwd"], "/work");
        assert_eq!(
            new["params"]["mcpServers"],
            json!([
                {"name": "hp", "command": "hp-mcp", "args": ["--x"],
                 "env": [{"name": "TOKEN", "value": "t"}]},
                {"type": "http", "name": "web", "url": "http://h/mcp",
                 "headers": [{"name": "A", "value": "b"}]}
            ])
        );
        // Unsupported client method answered with method-not-found.
        let reply = log.iter().find(|m| m["id"] == json!(900)).unwrap();
        assert_eq!(reply["error"]["code"], -32601);
        // Allow picks allow_once, not allow_always.
        let perm = log.iter().find(|m| m["id"] == json!(5)).unwrap();
        assert_eq!(perm["result"]["outcome"]["optionId"], "y");
    }

    #[test]
    fn acp_mcp_entries_pass_through() {
        let entry = json!({"type": "http", "name": "honeypot", "url": "http://h/mcp",
            "headers": [{"name": "Authorization", "value": "Bearer t"}]});
        assert_eq!(
            mcp_servers(Some(&json!({"mcpServers": [entry.clone()]}))),
            json!([entry.clone()])
        );
        assert_eq!(mcp_servers(Some(&json!([entry.clone()]))), json!([entry]));
        assert_eq!(mcp_servers(None), json!([]));
    }

    #[tokio::test]
    async fn deny_selects_reject_option_and_fails_tool() {
        let (mut s, _log) = connect(SessionSpec::default()).await;
        s.send("hello".into()).await.unwrap();
        let events = drain(&mut s).await;
        let Some(HarnessEvent::PermissionRequested { request_id, .. }) = events.last() else {
            panic!("no permission");
        };
        s.answer_permission(&request_id.clone(), PermissionDecision::Deny)
            .await
            .unwrap();
        let rest = drain(&mut s).await;
        assert!(matches!(
            rest[0],
            HarnessEvent::ToolResult { is_error: true, .. }
        ));
        let err = s
            .answer_permission("nope", PermissionDecision::Allow)
            .await
            .unwrap_err();
        assert!(matches!(err, HarnessError::UnknownPermission(_)));
    }

    #[tokio::test]
    async fn resume_uses_session_load_and_drops_replay() {
        let spec = SessionSpec {
            resume: Some("old-sess".into()),
            ..SessionSpec::default()
        };
        let (mut s, log) = connect(spec).await;
        assert_eq!(s.session_id(), Some("old-sess"));
        let events = drain(&mut s).await;
        assert_eq!(
            events,
            vec![HarnessEvent::SessionStarted {
                session_id: "old-sess".into()
            }]
        );
        let log = log.lock().unwrap();
        let load = log.iter().find(|m| m["method"] == "session/load").unwrap();
        assert_eq!(load["params"]["sessionId"], "old-sess");
        assert!(log.iter().all(|m| m["method"] != "session/new"));
    }

    #[tokio::test]
    async fn images_become_image_blocks_when_the_agent_declares_them() {
        let (mut s, log) = connect(SessionSpec::default()).await;
        assert_eq!(s.mid_turn(), MidTurn::Queue);
        assert!(s.accepts_images());
        s.send(UserMessage {
            text: "hello".into(),
            images: vec![crate::ImageInput {
                media_type: "image/png".into(),
                data: vec![1, 2, 3],
            }],
        })
        .await
        .unwrap();
        drain(&mut s).await;
        let log = log.lock().unwrap();
        let prompt = log
            .iter()
            .find(|m| m["method"] == "session/prompt")
            .unwrap();
        let blocks = prompt["params"]["prompt"].as_array().unwrap();
        assert_eq!(
            blocks.last().unwrap(),
            &json!({"type": "image", "mimeType": "image/png", "data": "AQID"})
        );
    }

    #[tokio::test]
    async fn plan_updates_carry_the_whole_list() {
        let (mut s, _) = connect(SessionSpec::default()).await;
        s.send("plan".into()).await.unwrap();
        let plans: Vec<_> = drain(&mut s)
            .await
            .into_iter()
            .filter(|e| matches!(e, HarnessEvent::Plan { .. }))
            .collect();
        let step = |title: &str, status| PlanStep {
            title: title.into(),
            status,
        };
        assert_eq!(
            plans,
            vec![
                HarnessEvent::Plan {
                    steps: vec![
                        step("Read", PlanStatus::Completed),
                        step("Write", PlanStatus::InProgress),
                        step("Test", PlanStatus::Pending),
                    ]
                },
                HarnessEvent::Plan { steps: vec![] },
            ]
        );
    }

    #[tokio::test]
    async fn quota_error_maps_to_quota_exhausted() {
        let (mut s, _) = connect(SessionSpec::default()).await;
        s.send("quota".into()).await.unwrap();
        let events = drain(&mut s).await;
        assert_eq!(events[1], HarnessEvent::QuotaExhausted { resets_at: None });
    }

    #[tokio::test]
    async fn stop_sends_cancel_and_ends_session() {
        let (mut s, log) = connect(SessionSpec::default()).await;
        s.send("slow".into()).await.unwrap();
        s.send("queued".into()).await.unwrap(); // queued, not sent mid-turn
        s.stop().await.unwrap();
        assert!(matches!(
            s.send("x".into()).await,
            Err(HarnessError::Closed)
        ));
        assert_eq!(s.next_event().await, None);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let log = log.lock().unwrap();
        assert!(log.iter().any(|m| m["method"] == "session/cancel"));
        assert_eq!(
            log.iter()
                .filter(|m| m["method"] == "session/prompt")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn process_exit_yields_exited() {
        let (mut s, _) = connect(SessionSpec::default()).await;
        s.send("die".into()).await.unwrap();
        let events = drain(&mut s).await;
        assert_eq!(events.last(), Some(&HarnessEvent::Exited { code: None }));
        assert!(matches!(
            s.send("x".into()).await,
            Err(HarnessError::Closed)
        ));
    }
}
