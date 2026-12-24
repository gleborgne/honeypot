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
//! Claude also plays turns nobody asked for, about its background commands. After `--resume`,
//! one about a command that was cut comes **before** the message of the human is read. Its
//! `result` line has `origin.kind == "task-notification"` (seen with 2.1.358): it does not
//! complete the turn while a message is unread.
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

mod account;
mod capabilities;
mod commands;
mod control;
mod parse;
mod signed_out;
mod todo;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_core::capabilities::hides_honeypot_tools;
use honeypot_core::{HarnessKind, SessionControls, SlashCommand, ToolSelection};
use honeypot_process::{SpawnSpec, SupervisedChild};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;

use crate::{
    Harness, HarnessError, HarnessEvent, HarnessSession, LiveSettings, MidTurn, OwnMeans,
    PermissionDecision, SessionSpec, UserMessage,
};
use capabilities::skills_root;
use control::{Answer, Control, control_response, is_own_turn, is_result};

pub(crate) use account::home_dir;
pub use account::{ClaudeAccount, SignIn, SignInProgress};
pub use capabilities::{claude_mcp_entry, install_session_skills, merged_mcp_config, skills_dir};
pub use parse::{Parser as StreamParser, is_replayed_user_message};
pub use signed_out::{env_is_set, external_auth, is_yes};

/// What a Claude process gets to exit after the end of its stdin, before it is killed. It may
/// be renewing its sign-in: killed then, it could lose it.
const STOP_GRACE: Duration = Duration::from_secs(5);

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

#[async_trait]
impl Harness for ClaudeHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Claude
    }

    fn own_means(&self, tools: &ToolSelection) -> OwnMeans {
        OwnMeans {
            plan: todo::is_available(tools),
            // `--permission-prompt-tool` is a tool of HoneyPot: Claude must see it.
            permissions: false,
        }
    }

    fn controls(&self) -> SessionControls {
        SessionControls::ALL
    }

    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        commands::list(&self.config, spec).await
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

        let external = external_auth(|name| {
            spec.env
                .get(name)
                .map_or_else(|| env_is_set(name), |v| is_yes(v))
        })
        .is_some();
        Ok(Box::new(ClaudeSession {
            child: Some(child),
            stdin,
            lines,
            parser: StreamParser::new().external_auth(external),
            external_auth: external,
            control: Control::default(),
            pending: VecDeque::new(),
            session_id: None,
            idle: true,
            exited: false,
            stderr_tail,
            mcp_file,
            grace: self.config.mid_turn_grace,
            sent: 0,
            acked: 0,
            replayed: false,
            heard: false,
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
    /// Absent once the session is dropped.
    child: Option<SupervisedChild>,
    stdin: Option<ChildStdin>,
    lines: mpsc::UnboundedReceiver<String>,
    parser: StreamParser,
    external_auth: bool,
    control: Control,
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
    /// Claude tells which messages it read.
    replayed: bool,
    /// Claude said or did something: it read the first message at least.
    heard: bool,
    /// Messages sent during the current turn.
    mid_turn_sends: u64,
    /// Turn end held while a message sent during the turn may start a new turn.
    held: Option<HarnessEvent>,
}

impl ClaudeSession {
    /// Whether a message sent during the turn may still be unread when a turn ends.
    fn may_start_another_turn(&self) -> bool {
        self.not_read() > 0
    }

    /// Messages Claude has not read, as far as it told.
    fn not_read(&self) -> u64 {
        if self.replayed {
            self.sent.saturating_sub(self.acked)
        } else {
            self.mid_turn_sends
        }
    }

    async fn write(&mut self, lines: &str) -> Result<(), HarnessError> {
        let stdin = self.stdin.as_mut().ok_or(HarnessError::Closed)?;
        stdin
            .write_all(lines.as_bytes())
            .await
            .map_err(|_| HarnessError::Closed)?;
        stdin.flush().await.map_err(|_| HarnessError::Closed)
    }

    async fn on_control_response(&mut self, response: &Value) {
        match self.control.answer(response) {
            Answer::Noted => self.finish_interrupt(),
            Answer::SettingsRefused(message) => self
                .pending
                .push_back(HarnessEvent::SettingsRefused { message }),
            Answer::InterruptRefused => {
                // The only way left to stop the turn: the caller resumes the session.
                let _ = self.stop().await;
                self.pending.push_back(HarnessEvent::Exited { code: None });
            }
        }
    }

    /// Reports the interruption once it is complete. Claude dropped what it had not read.
    fn finish_interrupt(&mut self) {
        if !self.control.take_interrupted() {
            return;
        }
        let unread = usize::try_from(self.not_read()).unwrap_or(usize::MAX);
        self.acked = self.sent;
        self.mid_turn_sends = 0;
        self.held = None;
        self.idle = true;
        self.pending.push_back(HarnessEvent::TurnStopped { unread });
    }

    /// What Claude is told before its stdin closes: without it, it would finish the turn.
    fn farewell(&mut self) -> String {
        if self.idle || self.exited {
            String::new()
        } else {
            self.control.interrupt(false)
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
        let code = match &mut self.child {
            Some(child) => child.wait().await.ok().and_then(|s| s.code()),
            None => None,
        };
        // After the wait: a caller that gives up during it asks again, and gets the end.
        self.exited = true;
        if code != Some(0) {
            let tail = self
                .stderr_tail
                .lock()
                .map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            if signed_out::stderr_is_signed_out(&tail, self.external_auth) {
                self.pending
                    .push_back(HarnessEvent::SignedOut { message: tail });
            } else if !tail.is_empty() {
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
        let message = serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": user_content(&message) },
            "parent_tool_use_id": null,
        });
        let mut line = message.to_string();
        line.push('\n');
        self.write(&line).await?;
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
            if let Some(response) = control_response(&line) {
                self.on_control_response(&response).await;
                continue;
            }
            if self.held.is_some() && serde_json::from_str::<Value>(line.trim()).is_ok() {
                // Claude started a turn for the unread message: the turn goes on.
                self.held = None;
                self.mid_turn_sends = 0;
            }
            if is_replayed_user_message(&line) {
                self.acked += 1;
                self.replayed = true;
                self.control.turn(true);
            }
            if self.control.interrupting() && is_result(&line) {
                // However this turn ended, it is the one that was stopped.
                let events = self.parser.parse_line(&line);
                self.pending.extend(
                    events
                        .into_iter()
                        .filter(|e| matches!(e, HarnessEvent::ContextUse { .. })),
                );
                self.control.turn(false);
                self.finish_interrupt();
                continue;
            }
            for event in self.parser.parse_line(&line) {
                self.heard |= matches!(
                    event,
                    HarnessEvent::Message { .. }
                        | HarnessEvent::ToolCall { .. }
                        | HarnessEvent::TurnCompleted { .. }
                );
                match &event {
                    HarnessEvent::SessionStarted { session_id } => {
                        if self.session_id.as_deref() == Some(session_id) {
                            continue;
                        }
                        self.session_id = Some(session_id.clone());
                    }
                    // Claude has yet to read a message: the turn of that one comes next.
                    HarnessEvent::TurnCompleted { .. }
                        if self.sent > self.acked && is_own_turn(&line) =>
                    {
                        continue;
                    }
                    HarnessEvent::TurnCompleted { .. } if self.may_start_another_turn() => {
                        self.held = Some(event);
                        continue;
                    }
                    HarnessEvent::TurnCompleted { .. }
                    | HarnessEvent::QuotaExhausted { .. }
                    | HarnessEvent::SignedOut { .. } => {
                        self.idle = true;
                        self.mid_turn_sends = 0;
                        if self.control.take_unanswered() {
                            self.pending.push_back(HarnessEvent::SettingsRefused {
                                message: "no answer".into(),
                            });
                        }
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

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        if self.idle || self.exited || self.control.interrupting() {
            return Ok(());
        }
        let line = self.control.interrupt(self.held.is_some());
        self.write(&line).await
    }

    async fn configure(&mut self, settings: LiveSettings) -> Result<(), HarnessError> {
        let lines = self.control.configure(&settings)?;
        self.write(&lines).await
    }

    fn unread(&self) -> usize {
        let unread = if self.replayed || self.heard {
            self.not_read()
        } else {
            // Nothing tells that it read anything, except a turn that was stopped.
            self.sent.saturating_sub(self.acked)
        };
        usize::try_from(unread).unwrap_or(usize::MAX)
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        let farewell = self.farewell();
        let stdin = self.stdin.take();
        if let Some(child) = &mut self.child {
            // The task that reads its output still runs: `lines` is open.
            child
                .stop_gently(stdin, farewell.as_bytes(), STOP_GRACE)
                .await;
            let _ = child.wait().await;
        }
        self.exited = true;
        self.pending.clear();
        self.held = None;
        Ok(())
    }
}

impl Drop for ClaudeSession {
    fn drop(&mut self) {
        // An abandoned session (cancelled run, lost caller) ends as gently as a stopped one,
        // without a caller. `SupervisedChild::drop` kills what is left.
        if let Some(mut child) = self.child.take().filter(|_| !self.exited) {
            let farewell = self.farewell();
            let stdin = self.stdin.take();
            let (_, closed) = mpsc::unbounded_channel();
            let lines = std::mem::replace(&mut self.lines, closed);
            honeypot_process::stop_in_background(async move {
                child
                    .stop_gently(stdin, farewell.as_bytes(), STOP_GRACE)
                    .await;
                drop(lines);
            });
        }
        if let Some(path) = &self.mcp_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests;
