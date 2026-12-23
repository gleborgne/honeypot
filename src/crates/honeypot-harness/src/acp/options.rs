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
}

impl ResumeMethod {
    pub(super) fn method(self) -> &'static str {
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
