//! What differs from one ACP agent to another.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use serde_json::Value;

/// How a session is resumed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ResumeMethod {
    /// `session/load`: the agent replays the history (dropped here).
    #[default]
    Load,
    /// `session/resume`: no replay.
    Resume,
    /// The one the agent declares in `initialize`; an agent that declares none cannot resume.
    Declared,
}

impl ResumeMethod {
    /// The method to call, given the `agentCapabilities` of the agent.
    pub(super) fn method(self, capabilities: &Value) -> Option<&'static str> {
        let resumes = !capabilities["sessionCapabilities"]["resume"].is_null();
        match self {
            Self::Load => Some("session/load"),
            Self::Resume => Some("session/resume"),
            Self::Declared if resumes => Some("session/resume"),
            Self::Declared if capabilities["loadSession"] == true => Some("session/load"),
            Self::Declared => None,
        }
    }
}

/// Where an ACP agent departs from the default behaviour.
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
    /// knows. Without it a tool is named by its `title`.
    pub tools: Option<Arc<dyn ToolTranslator>>,
    /// `(configId, value)` pairs set with `session/set_config_option`, in this order, once
    /// the session is opened or resumed. A refused value fails the start.
    pub config: Vec<(&'static str, String)>,
    /// The model and the effort, for an agent whose options are found by category
    /// (`settings.rs`) rather than by an id known in advance.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The input of a call that is still `pending` is not complete: wait for the next message
    /// about it.
    pub late_input: bool,
    /// Refuse to start with an agent that cannot reach an MCP server over HTTP, as HoneyPot's
    /// own: it would run without HoneyPot's tools.
    pub needs_http_mcp: bool,
}

/// Reads the tool calls of one agent.
pub trait ToolTranslator: std::fmt::Debug + Send + Sync {
    /// The name and input of `tool_call`, in the vocabulary of the permission policy
    /// (`Bash` with `command`, `Write` with `file_path`, `mcp__server__tool`…).
    fn translate(&self, tool_call: &Value) -> (String, Value);
    /// Allowed at once, without asking the permission policy or the human. Takes what
    /// [`ToolTranslator::translate`] returned.
    fn pre_approved(&self, tool: &str, input: &Value) -> bool;
    /// Whether the call only reads what the agent itself wrote down during this session (a long
    /// result, for example): allowed at once too. `session` is the id of the ACP session.
    fn reads_own_output(&self, _session: &str, _tool: &str, _input: &Value) -> bool {
        false
    }
    /// The file of the picture a finished call made, for an agent whose result does not name
    /// it. `session` is the id of the ACP session, `since` when the call began.
    fn drawn(
        &self,
        _session: &str,
        _tool: &str,
        _input: &Value,
        _since: SystemTime,
    ) -> Option<PathBuf> {
        None
    }
}
