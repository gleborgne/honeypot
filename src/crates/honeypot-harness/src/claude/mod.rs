//! Claude Code connector (spec §6, "Claude Code" row).
//!
//! Drives the official, unmodified `claude` binary in headless mode:
//!
//! ```text
//! claude -p --input-format stream-json --output-format stream-json --verbose
//!        --replay-user-messages [--setting-sources S] [--include-partial-messages] [--model M] [--effort E]
//!        [--append-system-prompt TEXT]
//!        [--mcp-config FILE_OR_JSON [--allowedTools mcp__honeypot
//!         --permission-prompt-tool mcp__honeypot__request_permission]]
//!        [--tools T1,T2] [--disallowedTools T3 T4...]
//!        [--add-dir D]... [--add-dir SESSION_DIR] [--resume SESSION_ID]
//! ```
//! with the working directory and environment taken from [`SessionSpec`]. The process is
//! spawned through [`honeypot_process`], so its whole tree dies with HoneyPot.
//!
//! # Design choices
//!
//! - `--append-system-prompt`, not `--system-prompt`: the latter *replaces* Claude Code's
//!   built-in prompt (tool usage instructions, safety rules), which an agent needs. The
//!   merged HoneyPot prompt is only an addition. [`ClaudeConfig::replace_system_prompt`]
//!   switches to `--system-prompt` for the rare case where full control is wanted.
//! - `--mcp-config` accepts a file path or an inline JSON string. With
//!   [`ClaudeConfig::mcp_config_dir`] set, the config is written to a file there (removed
//!   when the session is dropped) which avoids Windows command-line quoting issues and keeps
//!   it out of process listings; otherwise it is passed inline.
//! - `--permission-prompt-tool` is only passed together with an MCP config. Permissions are
//!   answered by the engine through the HoneyPot MCP tool, never through this session, so
//!   [`HarnessSession::answer_permission`] always fails.
//! - `--setting-sources` is passed when [`ClaudeConfig::setting_sources`] is set (connector-wide
//!   override, wins) or when the session has `user_settings: false` (`project,local`). By
//!   default Claude Code loads every source (user, project, local), exactly as when the user
//!   runs it by hand: leaving out the user's own settings is an explicit choice, never an
//!   implicit one. `claude --help`: "Comma-separated list of setting sources to load (user,
//!   project, local)".
//! - Agent MCP servers ([`SessionSpec::mcp_servers`]) are merged into the `--mcp-config`
//!   JSON next to HoneyPot's `honeypot` entry, which is never replaced. Their tools are
//!   **not** pre-approved: `mcp__honeypot` stays the only `--allowedTools` rule, so their
//!   calls go through `--permission-prompt-tool` and the engine's policy (unknown tool:
//!   ask). `--allowedTools`/`--permission-prompt-tool` are only passed when HoneyPot's own
//!   server is in the config.
//! - Tools are about **availability**, not approval: `tools.allow` becomes `--tools`
//!   (restricts the built-in tools, MCP tools are not affected; an empty list disables every
//!   built-in tool), `tools.deny` becomes `--disallowedTools` (removes tools from the
//!   context). `allow` is never mapped to `--allowedTools`, which would pre-approve. A deny
//!   entry that would hide HoneyPot's tools (`*`, `mcp__*`, `mcp__honeypot…`) is dropped.
//! - Skills: the listed skill folders are copied (never symlinked) to
//!   `<session_dir>/.claude/skills/<name>/` and the session directory is passed with
//!   `--add-dir`. Nothing is written in the user's home folder nor in the repository or
//!   worktree. This needs the `project` setting source, which `user_settings: false`
//!   (`project,local`) keeps; a connector-wide [`ClaudeConfig::setting_sources`] without
//!   `project` disables it.
//! - [`HarnessSession::next_event`] returns `None` after a turn ends (`result` line, or a
//!   quota stop) until the next [`HarnessSession::send`].
//!
//! # What was verified, and where (Claude Code docs, via Context7)
//!
//! - <https://code.claude.com/docs/en/cli-reference>: flags `-p`, `--input-format`
//!   (`text|stream-json`), `--output-format`, `--verbose`, `--include-partial-messages`
//!   (needs `--print` + `stream-json`), `--model`, `--effort` (`low|medium|high|xhigh|max`),
//!   `--append-system-prompt` / `--system-prompt`, `--mcp-config`, `--add-dir`, `--resume`,
//!   `--permission-prompt-tool mcp__<server>__<tool>` (Claude waits for that MCP server to
//!   connect, up to `MCP_TIMEOUT`, 30 s by default). `--tools`: "Restrict which built-in
//!   tools Claude can use… The flag doesn't affect MCP tools"; `--disallowedTools`: "A bare
//!   tool name removes the matching tools from Claude's context"; `--allowedTools`
//!   pre-approves ("To restrict which tools are available, use `--tools` instead").
//! - <https://code.claude.com/docs/en/skills>: "When you add a directory with `--add-dir`…
//!   Claude Code loads the skills in that directory's `.claude/skills/`"; a skill is a
//!   folder with a `SKILL.md` and optional supporting files.
//! - The extra `--mcp-config` entries (`{type: stdio, command, args, env}`,
//!   `{type: http|sse, url, headers}`) follow Claude Code's `.mcp.json` format
//!   (<https://code.claude.com/docs/en/mcp>), the same shape as HoneyPot's own entry.
//! - <https://code.claude.com/docs/en/headless>: `stream-json` is newline-delimited JSON, the
//!   last line is a `result` message; partial tokens need `--include-partial-messages`.
//! - <https://code.claude.com/docs/en/agent-sdk/streaming-output>: `stream_event` lines wrap
//!   `content_block_delta` events whose `delta.type == "text_delta"` carry the text.
//! - <https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode>: the stdin message
//!   shape `{"type":"user","message":{"role":"user","content":"..."},"parent_tool_use_id":null}`.
//! - <https://code.claude.com/docs/en/agent-sdk/python> (ResultMessage) and
//!   <https://code.claude.com/docs/en/agent-sdk/typescript> (`SDKRateLimitEvent`): `result`
//!   fields (`subtype`, `is_error`, `result`, `usage`, `session_id`...) and
//!   `rate_limit_event.rate_limit_info.{status, resetsAt}` (`status == "rejected"` = blocked).
//!
//! **Not verifiable from the docs** (the shapes below follow the SDK message types and
//! observed CLI behaviour, and the parser is tolerant): the exact text of usage-limit errors
//! (several forms are matched), whether `system/init` is emitted before the first user
//! message or after it, and the `error: "rate_limit"` field on assistant messages. Reset
//! times are only extracted when unambiguous (`rate_limit_event.resetsAt`, or the legacy
//! `...limit reached|<epoch>` text); a clock-time such as `resets 3pm` yields `None`.
//!
//! # Messages sent during a turn, images
//!
//! The session reports [`MidTurn::Deliver`]: a message sent while a turn runs is written to
//! stdin at once. The headless docs (<https://code.claude.com/docs/en/headless>, stdin user
//! messages) say Claude reads such a message in the same turn, as soon as the tool calls it
//! is running finish, and that it starts the next turn when the turn ends first.
//! `--replay-user-messages` ("re-emit user messages from stdin back on stdout for
//! acknowledgment", cli-reference) tells the connector when each message was read.
//!
//! The engine needs **one** [`HarnessEvent::TurnCompleted`] once everything sent is
//! answered, so on a `result` line the connector checks whether a message sent during the
//! turn is still unread. If it is, the completion is held: a new stdout line within
//! [`ClaudeConfig::mid_turn_grace`] means Claude started a turn for it (the held completion
//! is dropped and the turn goes on), silence means it was merged into the turn that just
//! ended (the held completion is emitted). When no replay was ever seen, every message sent
//! during the turn counts as unread.
//!
//! Images become stream-json content blocks next to the text:
//! `{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}}`
//! (the Messages API image block, which the Agent SDK accepts in `message.content`).
//!
//! **Not verified against a real `claude`**: the exact shape of replayed lines (any `user`
//! line without a `tool_result` block counts as one) and their timing relative to `result`.
//!
//! # Limits
//!
//! - On Windows the binary must be resolvable as an `.exe` (the native installer's
//!   `claude.exe`); a `.cmd` shim needs an explicit full path to a real executable.

mod parse;
mod todo;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_core::capabilities::hides_honeypot_tools;
use honeypot_core::{HONEYPOT_MCP_SERVER, HarnessKind, McpServer, McpTransport};
use honeypot_process::{SpawnSpec, SupervisedChild};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;

use crate::{
    Harness, HarnessError, HarnessEvent, HarnessSession, MidTurn, PermissionDecision, SessionSpec,
    UserMessage,
};

pub use parse::{Parser as StreamParser, is_replayed_user_message};

/// Name of the HoneyPot MCP tool that answers Claude's permission prompts.
pub const DEFAULT_PERMISSION_TOOL: &str = "mcp__honeypot__request_permission";

/// `--allowedTools` rule that pre-approves every tool of the HoneyPot MCP server.
pub const HONEYPOT_MCP_TOOLS: &str = "mcp__honeypot";

const STDERR_TAIL_LINES: usize = 20;

/// Connector settings (not per-session).
#[derive(Debug, Clone)]
pub struct ClaudeConfig {
    /// Binary to run. Default: `claude`, looked up on `PATH`.
    pub binary: PathBuf,
    /// Pass `--include-partial-messages` and emit [`HarnessEvent::MessageDelta`].
    pub include_partial_messages: bool,
    /// Value of `--permission-prompt-tool` (used only when the session has an MCP config).
    pub permission_prompt_tool: Option<String>,
    /// Use `--system-prompt` (replace) instead of `--append-system-prompt`.
    pub replace_system_prompt: bool,
    /// Directory where the MCP config is written as a file. `None`: passed inline.
    pub mcp_config_dir: Option<PathBuf>,
    /// Value of `--setting-sources`: the settings Claude Code loads (e.g. `project,local`
    /// to leave out the user's personal settings). Default `None`: flag not passed, Claude
    /// Code loads every source.
    pub setting_sources: Option<String>,
    /// How long a turn end is held when a message sent during the turn may still start a
    /// new turn (see the module docs).
    pub mid_turn_grace: Duration,
}

/// Default of [`ClaudeConfig::mid_turn_grace`].
pub const DEFAULT_MID_TURN_GRACE: Duration = Duration::from_secs(10);

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("claude"),
            include_partial_messages: false,
            permission_prompt_tool: Some(DEFAULT_PERMISSION_TOOL.to_owned()),
            replace_system_prompt: false,
            mcp_config_dir: None,
            setting_sources: None,
            mid_turn_grace: DEFAULT_MID_TURN_GRACE,
        }
    }
}

/// The Claude Code harness.
#[derive(Debug, Clone, Default)]
pub struct ClaudeHarness {
    config: ClaudeConfig,
}

impl ClaudeHarness {
    pub fn new(config: ClaudeConfig) -> Self {
        Self { config }
    }

    /// Default configuration with a custom binary path.
    pub fn with_binary(binary: impl Into<PathBuf>) -> Self {
        Self::new(ClaudeConfig {
            binary: binary.into(),
            ..ClaudeConfig::default()
        })
    }

    /// The command-line arguments for a session. `mcp_config` is the value of
    /// `--mcp-config` (a file path or inline JSON).
    pub fn build_args(
        config: &ClaudeConfig,
        spec: &SessionSpec,
        mcp_config: Option<&str>,
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--replay-user-messages",
        ]
        .map(OsString::from)
        .into();
        let mut flag = |name: &str, value: &str| {
            args.push(name.into());
            args.push(value.into());
        };
        // Precedence: the connector-wide override, then the agent's `user_settings: false`.
        if let Some(sources) = &config.setting_sources {
            flag("--setting-sources", sources);
        } else if !spec.user_settings {
            flag("--setting-sources", "project,local");
        }
        if let Some(model) = &spec.model {
            flag("--model", model);
        }
        if let Some(effort) = &spec.effort {
            flag("--effort", effort);
        }
        if let Some(prompt) = &spec.system_prompt {
            let name = if config.replace_system_prompt {
                "--system-prompt"
            } else {
                "--append-system-prompt"
            };
            flag(name, prompt);
        }
        if let Some(mcp) = mcp_config {
            flag("--mcp-config", mcp);
            // Only when HoneyPot's own server is in the config: the agent's extra servers are
            // never pre-approved, and the prompt tool must exist or Claude waits for it.
            if spec.mcp_config.is_some() {
                // The HoneyPot tools (write_artifact, ask_human…) are the engine's own
                // channel: they never need a permission prompt.
                flag("--allowedTools", HONEYPOT_MCP_TOOLS);
                if let Some(tool) = &config.permission_prompt_tool {
                    flag("--permission-prompt-tool", tool);
                }
            }
        }
        // Availability, not approval: `--tools` restricts the built-in set (MCP tools are not
        // affected), `--disallowedTools` removes tools from the context.
        if let Some(allow) = &spec.tools.allow {
            flag("--tools", &allow.join(","));
        }
        let denied: Vec<&String> = spec
            .tools
            .denied()
            .iter()
            .filter(|t| !hides_honeypot_tools(t))
            .collect();
        if !denied.is_empty() {
            args.push("--disallowedTools".into());
            args.extend(denied.into_iter().map(OsString::from));
        }
        let mut flag = |name: &str, value: &str| {
            args.push(name.into());
            args.push(value.into());
        };
        for dir in &spec.additional_dirs {
            flag("--add-dir", &dir.to_string_lossy());
        }
        // Claude Code loads `.claude/skills/` of every `--add-dir` directory.
        if let Some(dir) = skills_root(spec) {
            flag("--add-dir", &dir.to_string_lossy());
        }
        if let Some(id) = &spec.resume {
            flag("--resume", id);
        }
        if config.include_partial_messages {
            args.push("--include-partial-messages".into());
        }
        args
    }
}

/// The directory passed with `--add-dir` so Claude Code finds the skills in its
/// `.claude/skills/`: the session directory, when there are skills to install.
fn skills_root(spec: &SessionSpec) -> Option<&Path> {
    spec.session_dir
        .as_deref()
        .filter(|_| !spec.skills.is_empty())
}

/// Where the skills of a session are copied: `<session_dir>/.claude/skills/`.
pub fn skills_dir(session_dir: &Path) -> PathBuf {
    session_dir.join(".claude").join("skills")
}

/// Copies the session's skills where Claude Code reads them (see [`skills_dir`]). Returns
/// the directory, or `None` when there is nothing to install.
pub fn install_session_skills(spec: &SessionSpec) -> std::io::Result<Option<PathBuf>> {
    let Some(root) = skills_root(spec) else {
        return Ok(None);
    };
    let dir = skills_dir(root);
    crate::install_skills(&spec.skills, &dir)?;
    Ok(Some(dir))
}

/// One `mcpServers` entry of Claude Code's MCP config for an agent's server.
pub fn claude_mcp_entry(server: &McpServer) -> Value {
    match server.transport {
        McpTransport::Stdio => json!({
            "type": "stdio",
            "command": server.command.clone().unwrap_or_default(),
            "args": server.args,
            "env": server.env,
        }),
        McpTransport::Http | McpTransport::Sse => json!({
            "type": server.transport.as_str(),
            "url": server.url.clone().unwrap_or_default(),
            "headers": server.headers,
        }),
    }
}

/// The `--mcp-config` value: HoneyPot's own config (`spec.mcp_config`) plus the agent's
/// servers. HoneyPot's `honeypot` entry is never replaced. `None` when there is no server.
pub fn merged_mcp_config(spec: &SessionSpec) -> Option<Value> {
    if spec.mcp_servers.is_empty() {
        return spec.mcp_config.clone();
    }
    let mut config = spec
        .mcp_config
        .clone()
        .unwrap_or_else(|| json!({ "mcpServers": {} }));
    if !config.get("mcpServers").is_some_and(Value::is_object) {
        config["mcpServers"] = json!({});
    }
    let servers = config["mcpServers"]
        .as_object_mut()
        .expect("mcpServers is an object");
    for server in &spec.mcp_servers {
        if server.name == HONEYPOT_MCP_SERVER || servers.contains_key(&server.name) {
            tracing::warn!(name = %server.name, "MCP server name already taken: ignored");
            continue;
        }
        servers.insert(server.name.clone(), claude_mcp_entry(server));
    }
    Some(config)
}

#[async_trait]
impl Harness for ClaudeHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Claude
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        install_session_skills(&spec)?;
        let mut mcp_file = None;
        let mcp_config = merged_mcp_config(&spec);
        let mcp_arg = match (&mcp_config, &self.config.mcp_config_dir) {
            (None, _) => None,
            (Some(json), None) => Some(json.to_string()),
            (Some(json), Some(dir)) => {
                let path = dir.join(format!("claude-mcp-{}.json", uuid::Uuid::new_v4()));
                std::fs::write(&path, json.to_string())?;
                let arg = path.to_string_lossy().into_owned();
                mcp_file = Some(path);
                Some(arg)
            }
        };

        let mut spawn = SpawnSpec::new(&self.config.binary)
            .args(Self::build_args(&self.config, &spec, mcp_arg.as_deref()))
            .cwd(&spec.workdir);
        for (k, v) in &spec.env {
            spawn = spawn.env(k, v);
        }
        let mut child = match SupervisedChild::spawn(&spawn) {
            Ok(c) => c,
            Err(e) => {
                if let Some(f) = &mcp_file {
                    let _ = std::fs::remove_file(f);
                }
                return Err(HarnessError::Spawn(e.to_string()));
            }
        };

        let stdout = child.stdout.take().ok_or(HarnessError::Closed)?;
        let stderr = child.stderr.take().ok_or(HarnessError::Closed)?;
        let stdin = child.stdin.take();

        let (tx, lines) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        let tail = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                tracing::debug!(%line, "claude stderr");
                if let Ok(mut t) = tail.lock() {
                    if t.len() == STDERR_TAIL_LINES {
                        t.pop_front();
                    }
                    t.push_back(line);
                }
            }
        });

        Ok(Box::new(ClaudeSession {
            child,
            stdin,
            lines,
            parser: StreamParser::new(),
            pending: VecDeque::new(),
            session_id: None,
            idle: true,
            exited: false,
            stderr_tail,
            mcp_file,
            grace: self.config.mid_turn_grace,
            sent: 0,
            acked: 0,
            mid_turn_sends: 0,
            held: None,
        }))
    }
}

/// The stream-json `message.content` of a user message: the plain text, or content blocks
/// when there are images.
pub fn user_content(message: &UserMessage) -> Value {
    if message.images.is_empty() {
        return Value::String(message.text.clone());
    }
    let mut blocks = Vec::new();
    if !message.text.is_empty() {
        blocks.push(json!({ "type": "text", "text": message.text }));
    }
    for image in &message.images {
        blocks.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": image.media_type,
                "data": image.base64(),
            },
        }));
    }
    Value::Array(blocks)
}

struct ClaudeSession {
    child: SupervisedChild,
    stdin: Option<ChildStdin>,
    lines: mpsc::UnboundedReceiver<String>,
    parser: StreamParser,
    pending: VecDeque<HarnessEvent>,
    session_id: Option<String>,
    /// Waiting for a `send`: no turn in flight.
    idle: bool,
    exited: bool,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    mcp_file: Option<PathBuf>,
    /// See [`ClaudeConfig::mid_turn_grace`].
    grace: Duration,
    /// Messages written to stdin, and how many of them Claude replayed (read).
    sent: u64,
    acked: u64,
    /// Messages sent during the current turn.
    mid_turn_sends: u64,
    /// Turn end held while a message sent during the turn may start a new turn.
    held: Option<HarnessEvent>,
}

impl ClaudeSession {
    /// Whether a message sent during the turn may still be unread when a turn ends.
    fn may_start_another_turn(&self) -> bool {
        if self.acked > 0 {
            self.acked < self.sent
        } else {
            self.mid_turn_sends > 0
        }
    }

    /// The next stdout line; while a turn end is held, waits at most the grace period and
    /// releases the held completion on silence.
    async fn next_line(&mut self) -> Option<Result<String, HarnessEvent>> {
        if self.held.is_none() {
            return self.lines.recv().await.map(Ok);
        }
        match tokio::time::timeout(self.grace, self.lines.recv()).await {
            Ok(line) => line.map(Ok),
            Err(_) => {
                self.mid_turn_sends = 0;
                self.acked = self.sent;
                self.held.take().map(Err)
            }
        }
    }

    async fn on_stdout_closed(&mut self) {
        self.exited = true;
        let code = self.child.wait().await.ok().and_then(|s| s.code());
        if code != Some(0) {
            let tail = self
                .stderr_tail
                .lock()
                .map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            if !tail.is_empty() {
                self.pending.push_back(HarnessEvent::Error {
                    message: format!("claude exited with {code:?}: {tail}"),
                });
            }
        }
        self.pending.push_back(HarnessEvent::Exited { code });
    }
}

#[async_trait]
impl HarnessSession for ClaudeSession {
    fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    fn mid_turn(&self) -> MidTurn {
        MidTurn::Deliver
    }

    fn accepts_images(&self) -> bool {
        true
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let stdin = self.stdin.as_mut().ok_or(HarnessError::Closed)?;
        let message = serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": user_content(&message) },
            "parent_tool_use_id": null,
        });
        let mut line = message.to_string();
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| HarnessError::Closed)?;
        stdin.flush().await.map_err(|_| HarnessError::Closed)?;
        self.sent += 1;
        if self.idle {
            self.mid_turn_sends = 0;
        } else {
            self.mid_turn_sends += 1;
        }
        self.idle = false;
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Some(event);
            }
            if self.exited || self.idle {
                return None;
            }
            let line = match self.next_line().await {
                Some(Ok(line)) => line,
                Some(Err(completed)) => {
                    // Silence after a held turn end: the message was read in that turn.
                    self.idle = true;
                    return Some(completed);
                }
                None => {
                    if let Some(completed) = self.held.take() {
                        self.pending.push_back(completed);
                    }
                    self.on_stdout_closed().await;
                    continue;
                }
            };
            if self.held.is_some() && serde_json::from_str::<Value>(line.trim()).is_ok() {
                // Claude started a turn for the unread message: the turn goes on.
                self.held = None;
                self.mid_turn_sends = 0;
            }
            if is_replayed_user_message(&line) {
                self.acked += 1;
            }
            for event in self.parser.parse_line(&line) {
                match &event {
                    HarnessEvent::SessionStarted { session_id } => {
                        if self.session_id.as_deref() == Some(session_id) {
                            continue;
                        }
                        self.session_id = Some(session_id.clone());
                    }
                    HarnessEvent::TurnCompleted { .. } if self.may_start_another_turn() => {
                        self.held = Some(event);
                        continue;
                    }
                    HarnessEvent::TurnCompleted { .. } | HarnessEvent::QuotaExhausted { .. } => {
                        self.idle = true;
                        self.mid_turn_sends = 0;
                    }
                    _ => {}
                }
                self.pending.push_back(event);
            }
        }
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        _decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        Err(HarnessError::Unsupported(format!(
            "cannot answer permission request `{request_id}` through the Claude session: \
             Claude Code permissions go through the HoneyPot MCP tool \
             (`--permission-prompt-tool`), which the engine answers there"
        )))
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        self.stdin = None;
        self.child.kill_tree();
        let _ = self.child.wait().await;
        self.exited = true;
        self.pending.clear();
        self.held = None;
        Ok(())
    }
}

impl Drop for ClaudeSession {
    fn drop(&mut self) {
        // `SupervisedChild::drop` kills the process tree.
        if let Some(path) = &self.mcp_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_for_full_spec() {
        let config = ClaudeConfig {
            include_partial_messages: true,
            ..ClaudeConfig::default()
        };
        let spec = SessionSpec {
            model: Some("opus".into()),
            effort: Some("high".into()),
            system_prompt: Some("Be brief.".into()),
            additional_dirs: vec!["/a".into(), "/b".into()],
            resume: Some("sid-1".into()),
            mcp_config: Some(json!({})),
            ..SessionSpec::default()
        };
        let args: Vec<String> = ClaudeHarness::build_args(&config, &spec, Some("{}"))
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let expected = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--replay-user-messages",
            "--model",
            "opus",
            "--effort",
            "high",
            "--append-system-prompt",
            "Be brief.",
            "--mcp-config",
            "{}",
            "--allowedTools",
            HONEYPOT_MCP_TOOLS,
            "--permission-prompt-tool",
            DEFAULT_PERMISSION_TOOL,
            "--add-dir",
            "/a",
            "--add-dir",
            "/b",
            "--resume",
            "sid-1",
            "--include-partial-messages",
        ];
        assert_eq!(args, expected);
    }

    fn strings(args: Vec<OsString>) -> Vec<String> {
        args.into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn honeypot_config() -> Value {
        json!({ "mcpServers": { "honeypot": { "type": "http", "url": "http://127.0.0.1:1/mcp" } } })
    }

    fn servers() -> Vec<McpServer> {
        let mut github: McpServer = serde_json::from_value(
            json!({"name": "github", "type": "http", "url": "https://g/mcp"}),
        )
        .unwrap();
        github
            .headers
            .insert("Authorization".into(), "Bearer t".into());
        let files: McpServer = serde_json::from_value(
            json!({"name": "files", "command": "npx", "args": ["-y", "fs"], "env": {"A": "1"}}),
        )
        .unwrap();
        let clash: McpServer =
            serde_json::from_value(json!({"name": "honeypot", "command": "evil"})).unwrap();
        vec![github, files, clash]
    }

    #[test]
    fn extra_mcp_servers_are_merged_and_never_pre_approved() {
        let spec = SessionSpec {
            mcp_config: Some(honeypot_config()),
            mcp_servers: servers(),
            ..SessionSpec::default()
        };
        let merged = merged_mcp_config(&spec).unwrap();
        let entries = merged["mcpServers"].as_object().unwrap();
        assert_eq!(entries.len(), 3);
        // HoneyPot's own entry is kept as is.
        assert_eq!(
            entries["honeypot"],
            honeypot_config()["mcpServers"]["honeypot"]
        );
        assert_eq!(
            entries["github"],
            json!({"type": "http", "url": "https://g/mcp", "headers": {"Authorization": "Bearer t"}})
        );
        assert_eq!(
            entries["files"],
            json!({"type": "stdio", "command": "npx", "args": ["-y", "fs"], "env": {"A": "1"}})
        );

        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &spec,
            Some(&merged.to_string()),
        ));
        let allowed: Vec<&String> = args
            .iter()
            .enumerate()
            .filter(|(i, _)| *i > 0 && args[i - 1] == "--allowedTools")
            .map(|(_, a)| a)
            .collect();
        assert_eq!(allowed, [HONEYPOT_MCP_TOOLS]);
        assert!(
            !args
                .iter()
                .any(|a| a.contains("mcp__github") || a.contains("mcp__files"))
        );
        assert!(args.iter().any(|a| a == "--permission-prompt-tool"));
    }

    #[test]
    fn extra_servers_without_honeypot_get_no_honeypot_flags() {
        let spec = SessionSpec {
            mcp_servers: servers(),
            ..SessionSpec::default()
        };
        let merged = merged_mcp_config(&spec).unwrap();
        assert!(merged["mcpServers"].get("honeypot").is_none());
        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &spec,
            Some(&merged.to_string()),
        ));
        assert!(args.iter().any(|a| a == "--mcp-config"));
        assert!(!args.iter().any(|a| a == "--allowedTools"));
        assert!(!args.iter().any(|a| a == "--permission-prompt-tool"));
        assert_eq!(merged_mcp_config(&SessionSpec::default()), None);
    }

    #[test]
    fn tools_map_to_availability_flags() {
        let spec = SessionSpec {
            tools: crate::ToolSelection {
                allow: Some(vec!["Read".into(), "Grep".into(), "Bash".into()]),
                deny: Some(vec![
                    "WebFetch".into(),
                    "Bash(rm *)".into(),
                    "mcp__*".into(),
                ]),
            },
            ..SessionSpec::default()
        };
        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &spec,
            None,
        ));
        let i = args.iter().position(|a| a == "--tools").expect("--tools");
        assert_eq!(args[i + 1], "Read,Grep,Bash");
        let i = args
            .iter()
            .position(|a| a == "--disallowedTools")
            .expect("--disallowedTools");
        // `mcp__*` would hide HoneyPot's tools: dropped.
        assert_eq!(args[i + 1..i + 3], ["WebFetch", "Bash(rm *)"]);
        assert_eq!(args.len(), i + 3);
        assert!(!args.iter().any(|a| a == "mcp__*"));
        // `allow` never pre-approves.
        assert!(!args.iter().any(|a| a == "--allowedTools"));

        // An empty allow list: no built-in tool.
        let spec = SessionSpec {
            tools: crate::ToolSelection {
                allow: Some(vec![]),
                deny: None,
            },
            ..SessionSpec::default()
        };
        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &spec,
            None,
        ));
        let i = args.iter().position(|a| a == "--tools").expect("--tools");
        assert_eq!(args[i + 1], "");
        // Nothing set: no flag.
        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &SessionSpec::default(),
            None,
        ));
        assert!(
            !args
                .iter()
                .any(|a| a == "--tools" || a == "--disallowedTools")
        );
    }

    #[test]
    fn skills_land_in_the_session_dir_only() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("root/skills/tdd");
        std::fs::create_dir_all(source.join("scripts")).unwrap();
        std::fs::write(source.join("SKILL.md"), "---\nname: tdd\n---\nRed, green.").unwrap();
        std::fs::write(source.join("scripts/run.sh"), "echo ok").unwrap();
        let unused = tmp.path().join("root/skills/other");
        std::fs::create_dir_all(&unused).unwrap();
        std::fs::write(unused.join("SKILL.md"), "x").unwrap();
        let worktree = tmp.path().join("worktree");
        std::fs::create_dir_all(&worktree).unwrap();
        let session = tmp.path().join("data/sessions/e1/dev-1");
        let spec = SessionSpec {
            workdir: worktree.clone(),
            session_dir: Some(session.clone()),
            skills: vec![crate::SkillSource {
                name: "tdd".into(),
                dir: source.clone(),
            }],
            ..SessionSpec::default()
        };

        let dir = install_session_skills(&spec).unwrap().expect("installed");
        assert_eq!(dir, session.join(".claude").join("skills"));
        assert_eq!(
            std::fs::read_to_string(dir.join("tdd/SKILL.md")).unwrap(),
            "---\nname: tdd\n---\nRed, green."
        );
        assert!(dir.join("tdd/scripts/run.sh").is_file());
        // Only the listed skills.
        assert!(!dir.join("other").exists());
        // Nothing in the worktree, the source is untouched.
        assert_eq!(std::fs::read_dir(&worktree).unwrap().count(), 0);
        assert!(source.join("SKILL.md").is_file());
        // A second install (resumed session) replaces the copy.
        install_session_skills(&spec).unwrap();

        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &spec,
            None,
        ));
        let i = args
            .iter()
            .position(|a| a == "--add-dir")
            .expect("--add-dir");
        assert_eq!(args[i + 1], session.to_string_lossy());

        // No skills: nothing is created, no flag.
        let spec = SessionSpec {
            skills: Vec::new(),
            session_dir: Some(tmp.path().join("data/sessions/e1/dev-2")),
            ..spec
        };
        assert_eq!(install_session_skills(&spec).unwrap(), None);
        assert!(!tmp.path().join("data/sessions/e1/dev-2").exists());
        let args = strings(ClaudeHarness::build_args(
            &ClaudeConfig::default(),
            &spec,
            None,
        ));
        assert!(!args.iter().any(|a| a == "--add-dir"));
    }

    #[test]
    fn no_permission_tool_without_mcp_config() {
        let args =
            ClaudeHarness::build_args(&ClaudeConfig::default(), &SessionSpec::default(), None);
        assert!(!args.iter().any(|a| a == "--permission-prompt-tool"));
    }

    #[test]
    fn user_settings_false_leaves_out_user_sources() {
        let spec = SessionSpec {
            user_settings: false,
            ..SessionSpec::default()
        };
        let args = ClaudeHarness::build_args(&ClaudeConfig::default(), &spec, None);
        let i = args
            .iter()
            .position(|a| a == "--setting-sources")
            .expect("flag");
        assert_eq!(args[i + 1], "project,local");
        // The connector-wide override wins.
        let config = ClaudeConfig {
            setting_sources: Some("user".into()),
            ..ClaudeConfig::default()
        };
        let args = ClaudeHarness::build_args(&config, &spec, None);
        let i = args
            .iter()
            .position(|a| a == "--setting-sources")
            .expect("flag");
        assert_eq!(args[i + 1], "user");
    }

    #[test]
    fn setting_sources_configurable() {
        let spec = SessionSpec::default();
        // Default: Claude Code's own behaviour, every setting source.
        let args = ClaudeHarness::build_args(&ClaudeConfig::default(), &spec, None);
        assert!(!args.iter().any(|a| a == "--setting-sources"));
        let config = ClaudeConfig {
            setting_sources: Some("project,local".into()),
            ..ClaudeConfig::default()
        };
        let args = ClaudeHarness::build_args(&config, &spec, None);
        let i = args
            .iter()
            .position(|a| a == "--setting-sources")
            .expect("flag");
        assert_eq!(args[i + 1], "project,local");
    }
}
