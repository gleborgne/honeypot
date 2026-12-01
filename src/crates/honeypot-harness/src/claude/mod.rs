//! Claude Code connector (spec §6, "Claude Code" row).
//!
//! Drives the official, unmodified `claude` binary in headless mode:
//!
//! ```text
//! claude -p --input-format stream-json --output-format stream-json --verbose
//!        [--setting-sources S] [--include-partial-messages] [--model M] [--effort E]
//!        [--append-system-prompt TEXT]
//!        [--mcp-config FILE_OR_JSON --allowedTools mcp__honeypot
//!         --permission-prompt-tool mcp__honeypot__request_permission]
//!        [--add-dir D]... [--resume SESSION_ID]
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
//!   connect, up to `MCP_TIMEOUT`, 30 s by default).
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
//! # Limits
//!
//! - On Windows the binary must be resolvable as an `.exe` (the native installer's
//!   `claude.exe`); a `.cmd` shim needs an explicit full path to a real executable.
//! - A message sent mid-turn may be merged into the running turn by Claude Code, or be
//!   answered by its own `result`; the connector reports whichever `result` lines arrive.

mod parse;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use honeypot_core::HarnessKind;
use honeypot_process::{SpawnSpec, SupervisedChild};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;

use crate::{Harness, HarnessError, HarnessEvent, HarnessSession, PermissionDecision, SessionSpec};

pub use parse::Parser as StreamParser;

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
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("claude"),
            include_partial_messages: false,
            permission_prompt_tool: Some(DEFAULT_PERMISSION_TOOL.to_owned()),
            replace_system_prompt: false,
            mcp_config_dir: None,
            setting_sources: None,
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
            // The HoneyPot tools (write_artifact, ask_human…) are the engine's own channel:
            // they never need a permission prompt.
            flag("--allowedTools", HONEYPOT_MCP_TOOLS);
            if let Some(tool) = &config.permission_prompt_tool {
                flag("--permission-prompt-tool", tool);
            }
        }
        for dir in &spec.additional_dirs {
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

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let mut mcp_file = None;
        let mcp_arg = match (&spec.mcp_config, &self.config.mcp_config_dir) {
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
        }))
    }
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
}

impl ClaudeSession {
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

    async fn send(&mut self, text: String) -> Result<(), HarnessError> {
        let stdin = self.stdin.as_mut().ok_or(HarnessError::Closed)?;
        let message = serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": text },
            "parent_tool_use_id": null,
        });
        let mut line = message.to_string();
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| HarnessError::Closed)?;
        stdin.flush().await.map_err(|_| HarnessError::Closed)?;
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
            let Some(line) = self.lines.recv().await else {
                self.on_stdout_closed().await;
                continue;
            };
            for event in self.parser.parse_line(&line) {
                match &event {
                    HarnessEvent::SessionStarted { session_id } => {
                        if self.session_id.as_deref() == Some(session_id) {
                            continue;
                        }
                        self.session_id = Some(session_id.clone());
                    }
                    HarnessEvent::TurnCompleted { .. } | HarnessEvent::QuotaExhausted { .. } => {
                        self.idle = true;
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
