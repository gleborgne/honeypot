//! Harness connectors (spec §6).
//!
//! HoneyPot speaks an internal format inspired by ACP (Agent Client Protocol):
//! new session, message sending, permission request, resume, MCP servers.
//! Each harness has a connector that translates this format to its official CLI.
//!
//! - [`Harness`] / [`HarnessSession`]: the common contract.
//! - [`fake::FakeHarness`]: replays scripted scenarios, with no LLM and no quota.
//!
//! Connectors: [`claude::ClaudeHarness`] (Claude Code CLI), [`codex::CodexHarness`]
//! (`codex app-server`), [`pi::PiHarness`] (`pi --mode rpc`), and over [`acp`]:
//! [`antigravity::AntigravityHarness`] (`agy acp`), [`opencode::OpencodeHarness`]
//! (`opencode acp`) and [`acp_agent::AcpAgentHarness`] (any other agent that speaks ACP).
//!
//! # Agent options per harness
//!
//! The agent YAML stays harness-neutral (`mcp_servers`, `skills`, `tools`,
//! `user_settings`); each connector translates what its harness can do and ignores the
//! rest. [`honeypot_core::HarnessKind::supports`] is the single source of truth, and
//! `honeypot validate` warns for every option the agent's harness ignores.
//!
//! | Option | Claude Code | Codex | Antigravity | OpenCode | Pi | Other ACP agent | Fake |
//! |---|---|---|---|---|---|---|---|
//! | `mcp_servers` | `--mcp-config` | thread `config` | ACP `mcpServers` | ACP `mcpServers` | extension | ACP `mcpServers` | recorded |
//! | `skills` | session dir + `--add-dir` | no | no | `skills.paths` | `--skill` | no | recorded |
//! | `tools.allow` | `--tools` | no | agent definition | `permission` | `--tools` | no | recorded |
//! | `tools.deny` | `--disallowedTools` | a few `config` switches | agent definition | `permission` | `--exclude-tools` | no | recorded |
//! | `user_settings: false` | `--setting-sources project,local` | no | no | no | no | no | recorded |
//!
//! Skills are copied ([`install_skills`]) into the session directory
//! ([`SessionSpec::session_dir`], in the data folder): never into the repository, the
//! worktree or the home folder, and never as symlinks.

pub mod account;
pub mod acp;
pub mod acp_agent;
pub mod antigravity;
pub mod claude;
pub mod codex;
mod commands;
pub mod doctor;
mod failures;
pub mod fake;
pub mod installer;
mod instructions;
mod json_rpc;
pub mod known_folders;
pub mod models;
pub mod opencode;
pub mod pi;
pub mod pictures;
pub mod sign_in;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use honeypot_core::HarnessKind;
pub use honeypot_core::TokenUsage;
use honeypot_core::models::HarnessModels;
pub use honeypot_core::{
    BackgroundCommand, BackgroundKind, BackgroundStatus, ContextUse, LimitReport, McpServer,
    McpTransport, PlanStatus, PlanStep, SessionControls, SlashCommand, ToolSelection,
};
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
    /// The command that starts the agent, for the ACP harness ([`acp_agent`]) only.
    #[serde(default)]
    pub command: Option<String>,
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
    /// The session to resume began under another account ([`account::carry`] brought it).
    #[serde(default)]
    pub other_account: bool,
    /// Extra environment variables (e.g. MCP session token).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Whether the harness loads the user's personal settings (agent `user_settings`).
    /// `true` (default): the harness behaves as when the user runs it by hand. `false`: the
    /// user's own settings are left out (Claude Code: `--setting-sources project,local`).
    /// Connectors without an equivalent ignore it.
    #[serde(default = "default_user_settings")]
    pub user_settings: bool,
    /// A private, empty-or-HoneyPot-owned directory for this session (in the data folder,
    /// never in a repository nor in the user's home folder). Connectors that must place files
    /// for the harness (skills…) write them there. `None`: nothing can be placed.
    #[serde(default)]
    pub session_dir: Option<PathBuf>,
    /// Skills to make available, copied by the connector into `session_dir` where its
    /// harness reads them.
    #[serde(default)]
    pub skills: Vec<SkillSource>,
    /// Extra MCP servers of the agent, besides HoneyPot's own (`mcp_config`). Their tools are
    /// never pre-approved.
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    /// Built-in tools available to the agent (availability, not approval).
    #[serde(default)]
    pub tools: ToolSelection,
    /// The agent only reads. Every connector still asks HoneyPot, which refuses the rest; those
    /// that can close more do it: the sandbox of Codex, the settings of Claude Code that allow
    /// a tool without asking.
    #[serde(default)]
    pub read_only: bool,
    /// Full access for a Codex run agent. `None` leaves Codex access settings unmanaged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_full_access: Option<bool>,
    /// The human answers this agent: a harness that can guess the answer proposes it (see
    /// [`HarnessSession::reply_suggestion`]). It costs a few tokens at each turn.
    #[serde(default)]
    pub suggests: bool,
}

/// A skill to install: a folder holding a `SKILL.md`, copied whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSource {
    /// Skill name (the name of the folder it is installed as).
    pub name: String,
    /// Source folder (in the root folder or a project's home folder).
    pub dir: PathBuf,
}

fn default_user_settings() -> bool {
    true
}

/// Copies every skill of `skills` into `<dest>/<name>/` (the whole folder, sub-folders
/// included), replacing what was there. Plain copies: no symlinks (Windows).
pub fn install_skills(skills: &[SkillSource], dest: &Path) -> std::io::Result<()> {
    for skill in skills {
        let target = dest.join(&skill.name);
        if target.exists() {
            std::fs::remove_dir_all(&target)?;
        }
        copy_dir(&skill.dir, &target)?;
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            // `fs::copy` follows a symlinked file: the copy holds its content.
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

impl Default for SessionSpec {
    fn default() -> Self {
        Self {
            workdir: PathBuf::new(),
            additional_dirs: Vec::new(),
            command: None,
            model: None,
            effort: None,
            system_prompt: None,
            mcp_config: None,
            resume: None,
            other_account: false,
            env: BTreeMap::new(),
            user_settings: true,
            session_dir: None,
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            tools: ToolSelection::default(),
            read_only: false,
            codex_full_access: None,
            suggests: false,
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
    /// A picture the agent put in its answer.
    Image {
        image: ImageInput,
    },
    ToolCall {
        #[serde(default)]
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
    /// The agent's own to-do list. Always the whole list: it replaces the previous one.
    Plan {
        steps: Vec<PlanStep>,
    },
    /// The agent is waiting for an answer via [`HarnessSession::answer_permission`].
    PermissionRequested {
        request_id: String,
        tool: String,
        #[serde(default)]
        input: serde_json::Value,
    },
    /// The harness offered to allow `tool` only for good, never once: it was refused.
    OnlyForGood {
        tool: String,
    },
    /// The agent waits again. `usage`: what this turn cost, never a running total. `None`: the
    /// harness does not say.
    TurnCompleted {
        #[serde(default)]
        usage: Option<TokenUsage>,
    },
    QuotaExhausted {
        #[serde(default)]
        resets_at: Option<Timestamp>,
    },
    /// What is left of the subscription, read along the way. Never written to a journal.
    Limits {
        report: LimitReport,
    },
    /// The turn ended because of [`HarnessSession::interrupt`]. The `unread` last messages
    /// sent never reached the agent.
    TurnStopped {
        #[serde(default)]
        unread: usize,
    },
    /// What the context of the agent holds now. An absent number is not known, or did not
    /// change.
    ContextUse {
        #[serde(flatten)]
        context: ContextUse,
    },
    /// The harness replaced the older messages of the conversation with a summary.
    Compacted {
        #[serde(default)]
        tokens_before: Option<u64>,
        #[serde(default)]
        tokens_after: Option<u64>,
    },
    /// A command which runs while the agent does something else started, or ended. The turn is
    /// not over while one runs.
    BackgroundCommand(BackgroundCommand),
    /// The harness is not signed in: what it was asked since the last completed turn has no
    /// answer. The session waits, like after [`HarnessEvent::QuotaExhausted`].
    SignedOut {
        message: String,
    },
    /// The settings of [`HarnessSession::configure`] did not apply: they need a new session.
    SettingsRefused {
        message: String,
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
/// What a harness does by itself: its agents need no HoneyPot tool for it. Only what is certain
/// is `true`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnMeans {
    /// It gives the to-do list of its agents ([`HarnessEvent::Plan`]).
    pub plan: bool,
    /// It asks for its permissions itself ([`HarnessEvent::PermissionRequested`]), not through
    /// a tool of HoneyPot.
    pub permissions: bool,
}

#[async_trait]
pub trait Harness: Send + Sync {
    fn kind(&self) -> HarnessKind;

    /// What it does by itself for an agent with these `tools`.
    fn own_means(&self, tools: &ToolSelection) -> OwnMeans {
        let _ = tools;
        OwnMeans::default()
    }

    /// What the human can do with its sessions.
    fn controls(&self) -> SessionControls {
        SessionControls::default()
    }

    /// Can its sessions start on this machine? Only looks for its command.
    fn is_installed(&self) -> bool {
        models::is_installed(self.kind())
    }

    /// The models it offers on this machine. Never an LLM call.
    async fn models(&self) -> Result<HarnessModels, models::ListError> {
        models::list(self.kind()).await
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError>;

    /// The commands a conversation started with `spec` offers, without starting it. Never an
    /// LLM call.
    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        let _ = spec;
        Err(HarnessError::Unsupported("list its commands".into()))
    }

    /// What is left of the subscription of the account `spec` starts (its `env`), as the
    /// harness itself says it. Never an LLM call, and never read from the sign-in files.
    async fn limits(&self, spec: SessionSpec) -> Result<LimitReport, HarnessError> {
        let _ = spec;
        Err(HarnessError::Unsupported("give its limits".into()))
    }
}

/// Image types a user message may carry (every connector that accepts images takes these).
pub const IMAGE_MEDIA_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// An image attached to a user message (pasted screenshot, image file).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageInput {
    /// One of [`IMAGE_MEDIA_TYPES`].
    pub media_type: String,
    /// Raw bytes (connectors encode them as their protocol wants, e.g. base64).
    #[serde(with = "base64_bytes")]
    pub data: Vec<u8>,
}

impl std::fmt::Debug for ImageInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageInput")
            .field("media_type", &self.media_type)
            .field("bytes", &self.data.len())
            .finish()
    }
}

impl ImageInput {
    /// The bytes as standard base64 (what Claude and ACP image blocks carry).
    pub fn base64(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(&self.data)
    }
}

mod base64_bytes {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD
            .decode(text.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}

/// A user message: text, plus optional images.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserMessage {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageInput>,
}

impl UserMessage {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            images: Vec::new(),
        }
    }

    /// Several messages as one (text joined by blank lines, images kept in order): what a
    /// harness that cannot take a message mid-turn gets at the next turn.
    pub fn merge(messages: impl IntoIterator<Item = UserMessage>) -> Self {
        let mut out = Self::default();
        for m in messages {
            if !m.text.is_empty() {
                if !out.text.is_empty() {
                    out.text.push_str("\n\n");
                }
                out.text.push_str(&m.text);
            }
            out.images.extend(m.images);
        }
        out
    }
}

impl From<String> for UserMessage {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}

impl From<&str> for UserMessage {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

/// What a session does with a message sent while a turn runs (spec §6, "Message en cours
/// de route").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidTurn {
    /// The session takes it now: the agent reads it during the running turn (or right after
    /// it). Either way the session emits **one** [`HarnessEvent::TurnCompleted`] once
    /// everything sent so far is answered.
    Deliver,
    /// The harness cannot take input during a turn: the caller keeps the message and sends it
    /// after [`HarnessEvent::TurnCompleted`], as a new turn.
    Queue,
}

/// Settings a session may change without a restart. Absent: unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveSettings {
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// A running agent session.
#[async_trait]
pub trait HarnessSession: Send {
    /// Harness session identifier, once known.
    fn session_id(&self) -> Option<&str>;

    /// Sends a user message (first message or mid-session message). A message sent while a
    /// turn runs follows [`HarnessSession::mid_turn`]; callers only send one mid-turn when it
    /// is [`MidTurn::Deliver`].
    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError>;

    /// How this session handles a message sent during a turn.
    fn mid_turn(&self) -> MidTurn {
        MidTurn::Queue
    }

    /// Whether user messages may carry images. A message with images sent to a session that
    /// does not accept them fails with [`HarnessError::Unsupported`].
    fn accepts_images(&self) -> bool {
        false
    }

    /// Next event. `None` = the session is waiting for input (message or permission)
    /// or has ended.
    async fn next_event(&mut self) -> Option<HarnessEvent>;

    /// After the end of a turn: what the human may want to answer, as the harness guesses it.
    /// It may never come: the caller chooses how long it waits, and may give up at any time.
    /// `None`: there will be none for this turn.
    async fn reply_suggestion(&mut self) -> Option<String> {
        None
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError>;

    /// Stops the running turn. The session goes on until [`HarnessEvent::TurnStopped`] (a
    /// turn that ends at the same moment may give [`HarnessEvent::TurnCompleted`] instead),
    /// then waits for a message.
    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        Err(HarnessError::Unsupported("interrupt".into()))
    }

    /// Changes settings of the running session. [`HarnessError::Unsupported`], or
    /// [`HarnessEvent::SettingsRefused`] later: the session must be resumed with them.
    async fn configure(&mut self, _settings: LiveSettings) -> Result<(), HarnessError> {
        Err(HarnessError::Unsupported("live settings".into()))
    }

    /// Sets the access of a managed Codex session from its next turn.
    fn set_codex_full_access(&mut self, _full: bool) {}

    /// How many of the last messages sent the agent has not read, as far as the harness told.
    /// Asked when the process is about to be stopped, or is gone.
    fn unread(&self) -> usize {
        0
    }

    /// Stops the harness process (and its subprocesses).
    async fn stop(&mut self) -> Result<(), HarnessError>;
}
