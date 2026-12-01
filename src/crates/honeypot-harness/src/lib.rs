//! Harness connectors (spec §6).
//!
//! HoneyPot speaks an internal format inspired by ACP (Agent Client Protocol):
//! new session, message sending, permission request, resume, MCP servers.
//! Each harness has a connector that translates this format to its official CLI.
//!
//! - [`Harness`] / [`HarnessSession`]: the common contract.
//! - [`fake::FakeHarness`]: replays scripted scenarios, with no LLM and no quota.
//!
//! Planned connectors: Claude Code (milestone 3), Codex via ACP (milestone 5).

pub mod acp;
pub mod claude;
pub mod codex;
pub mod fake;

use std::collections::BTreeMap;
use std::path::PathBuf;

use async_trait::async_trait;
use honeypot_core::HarnessKind;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Everything needed to start (or resume) an agent session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSpec {
    /// Starting directory: isolated session directory, repository, or home folder (chat).
    pub workdir: PathBuf,
    /// Additional accessible repositories (or worktrees) ("additional directories").
    #[serde(default)]
    pub additional_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// Merged system prompt (project + agent).
    #[serde(default)]
    pub system_prompt: Option<String>,
    /// Config of the MCP servers to plug in (including HoneyPot's own).
    #[serde(default)]
    pub mcp_config: Option<serde_json::Value>,
    /// Harness session identifier to resume.
    #[serde(default)]
    pub resume: Option<String>,
    /// Extra environment variables (e.g. MCP session token).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Whether the harness loads the user's personal settings (agent `user_settings`).
    /// `true` (default): the harness behaves as when the user runs it by hand. `false`: the
    /// user's own settings are left out (Claude Code: `--setting-sources project,local`).
    /// Connectors without an equivalent ignore it.
    #[serde(default = "default_user_settings")]
    pub user_settings: bool,
}

fn default_user_settings() -> bool {
    true
}

impl Default for SessionSpec {
    fn default() -> Self {
        Self {
            workdir: PathBuf::new(),
            additional_dirs: Vec::new(),
            model: None,
            effort: None,
            system_prompt: None,
            mcp_config: None,
            resume: None,
            env: BTreeMap::new(),
            user_settings: true,
        }
    }
}

/// What a session sends back to the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HarnessEvent {
    /// Harness session identifier (for resuming).
    SessionStarted {
        session_id: String,
    },
    /// Chunk of text being typed: ephemeral, never written to the journal.
    MessageDelta {
        text: String,
    },
    /// Complete agent message, at end of turn.
    Message {
        text: String,
    },
    ToolCall {
        id: String,
        name: String,
        #[serde(default)]
        input: serde_json::Value,
    },
    ToolResult {
        id: String,
        #[serde(default)]
        output: serde_json::Value,
        #[serde(default)]
        is_error: bool,
    },
    /// The agent is waiting for an answer via [`HarnessSession::answer_permission`].
    PermissionRequested {
        request_id: String,
        tool: String,
        #[serde(default)]
        input: serde_json::Value,
    },
    TurnCompleted {
        #[serde(default)]
        usage: Option<TokenUsage>,
    },
    QuotaExhausted {
        #[serde(default)]
        resets_at: Option<Timestamp>,
    },
    Error {
        message: String,
    },
    /// The harness process has stopped.
    Exited {
        #[serde(default)]
        code: Option<i32>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow,
    Deny,
}

#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    #[error("cannot launch the harness: {0}")]
    Spawn(String),
    #[error("the session has ended")]
    Closed,
    #[error("unknown permission request: {0}")]
    UnknownPermission(String),
    #[error("unsupported operation: {0}")]
    Unsupported(String),
    #[error("invalid scenario: {0}")]
    Script(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A harness: knows how to open sessions.
#[async_trait]
pub trait Harness: Send + Sync {
    fn kind(&self) -> HarnessKind;

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError>;
}

/// A running agent session.
#[async_trait]
pub trait HarnessSession: Send {
    /// Harness session identifier, once known.
    fn session_id(&self) -> Option<&str>;

    /// Sends a user message (first message or mid-session message).
    async fn send(&mut self, text: String) -> Result<(), HarnessError>;

    /// Next event. `None` = the session is waiting for input (message or permission)
    /// or has ended.
    async fn next_event(&mut self) -> Option<HarnessEvent>;

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError>;

    /// Stops the harness process (and its subprocesses).
    async fn stop(&mut self) -> Result<(), HarnessError>;
}
