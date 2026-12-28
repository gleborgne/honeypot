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
//!        --settings {"permissions":{"ask":[artifact tools]}}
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
//! - A session that only reads ([`SessionSpec::read_only`]) gets `--setting-sources ""` and
//!   `--strict-mcp-config`: a rule or a server of the person could let it write without asking.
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
//! - Artifacts (pages on claude.ai, and `/design`) are turned on, and always ask before they
//!   publish: see `artifacts.rs`.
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
//! The session reports [`MidTurn::Deliver`](crate::MidTurn): a message sent while a turn runs is written to
//! stdin at once. The headless docs (<https://code.claude.com/docs/en/headless>, stdin user
//! messages) say Claude reads such a message in the same turn, as soon as the tool calls it
//! is running finish, and that it starts the next turn when the turn ends first.
//! `--replay-user-messages` ("re-emit user messages from stdin back on stdout for
//! acknowledgment", cli-reference) tells the connector when each message was read.
//!
//! The engine needs **one** [`HarnessEvent::TurnCompleted`](crate::HarnessEvent) once everything sent is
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
//! # Background commands
//!
//! A command started with `run_in_background` ends after the words of the agent, and Claude then
//! starts a turn by itself to read the result. It dies with the process, so a turn is not over
//! while one runs: the completion is held, for [`ClaudeConfig::background_wait`] at most, and
//! the turn Claude starts takes its place. Claude tells about them with `system` lines (seen
//! with 2.1.358, in no documentation): `background_tasks_changed` (the whole list of what runs),
//! `task_started`, `task_updated` and `task_notification`. They become
//! [`HarnessEvent::BackgroundCommand`]. An interruption during this wait also stops the commands
//! (`stop_task`): `interrupt` alone leaves them running.
//!
//! [`HarnessEvent::BackgroundCommand`]: crate::HarnessEvent::BackgroundCommand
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

mod artifacts;
mod background;
mod capabilities;
mod commands;
mod control;
mod limits;
mod parse;
mod session;
mod signed_out;
mod suggestion;
mod todo;

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use honeypot_core::capabilities::hides_honeypot_tools;
use honeypot_core::{HarnessKind, LimitReport, SessionControls, SlashCommand, ToolSelection};
use serde_json::{Value, json};

use crate::{Harness, HarnessError, HarnessSession, OwnMeans, SessionSpec, UserMessage};
use capabilities::skills_root;
use session::ClaudeSession;

pub use capabilities::{claude_mcp_entry, install_session_skills, merged_mcp_config, skills_dir};
pub use parse::{Parser as StreamParser, is_replayed_user_message};
pub use signed_out::{env_is_set, external_auth, is_yes};

/// Name of the HoneyPot MCP tool that answers Claude's permission prompts.
pub const DEFAULT_PERMISSION_TOOL: &str = "mcp__honeypot__request_permission";

/// `--allowedTools` rule that pre-approves every tool of the HoneyPot MCP server.
pub const HONEYPOT_MCP_TOOLS: &str = "mcp__honeypot";

/// Connector settings (not per-session).
#[derive(Debug, Clone)]
pub struct ClaudeConfig {
    /// Binary to run. Default: `claude`, looked up on `PATH`.
    pub binary: PathBuf,
    /// Pass `--include-partial-messages` and emit [`HarnessEvent::MessageDelta`](crate::HarnessEvent).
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
    /// How long a turn end is held while background commands of the agent still run (see the
    /// module docs).
    pub background_wait: Duration,
}

/// Default of [`ClaudeConfig::mid_turn_grace`].
pub const DEFAULT_MID_TURN_GRACE: Duration = Duration::from_secs(10);

/// Default of [`ClaudeConfig::background_wait`].
pub const DEFAULT_BACKGROUND_WAIT: Duration = Duration::from_secs(30 * 60);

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
            background_wait: DEFAULT_BACKGROUND_WAIT,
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
        // Precedence: the connector-wide override, a read-only session (no settings file: a rule
        // of the project could allow a tool without asking), the agent's `user_settings: false`.
        if spec.read_only {
            flag("--setting-sources", "");
        } else if let Some(sources) = &config.setting_sources {
            flag("--setting-sources", sources);
        } else if !spec.user_settings {
            flag("--setting-sources", "project,local");
        }
        if spec.suggests && !spec.read_only {
            flag("--prompt-suggestions", "true");
        }
        if spec.read_only {
            // Without this, the servers of the person would start too.
            args.push("--strict-mcp-config".into());
        }
        let mut flag = |name: &str, value: &str| {
            args.push(name.into());
            args.push(value.into());
        };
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
        if spec.resume.is_some() && spec.other_account {
            args.push("--allow-account-switch".into());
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

    fn own_means(&self, _tools: &ToolSelection) -> OwnMeans {
        OwnMeans {
            // Recent versions often have no to-do tool. When there is one, its list is read.
            plan: false,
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

    async fn limits(&self, spec: SessionSpec) -> Result<LimitReport, HarnessError> {
        limits::read(&self.config, spec).await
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

        let args = Self::build_args(&self.config, &spec, mcp_arg.as_deref());
        let session = ClaudeSession::open(&self.config, &spec, args, mcp_file)?;
        Ok(Box::new(session))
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

#[cfg(test)]
mod tests;
