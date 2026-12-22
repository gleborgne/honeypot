//! Asking the human: questions and permissions.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskHumanRequest {
    /// The question for the human. Be specific and self-contained.
    pub question: String,
    /// Optional list of suggested answers the human can pick from.
    #[serde(default)]
    pub options: Vec<String>,
    /// Optional background that helps the human answer.
    #[serde(default)]
    pub context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskHumanResponse {
    /// The human's answer.
    pub answer: String,
}

// ---- request_permission --------------------------------------------------------------------

/// Input sent by Claude Code to a `--permission-prompt-tool`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PermissionRequest {
    /// Name of the tool the agent wants to use.
    pub tool_name: String,
    /// The input the agent wants to pass to that tool.
    #[serde(default)]
    pub input: Value,
    /// Identifier of the pending tool use, when the harness provides it.
    #[serde(default)]
    pub tool_use_id: Option<String>,
}

/// Decision in the exact shape Claude Code expects from a permission prompt tool.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "behavior", rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow {
        /// The (possibly modified) input to run the tool with. Pass the original input
        /// back unchanged to approve as-is.
        #[serde(rename = "updatedInput")]
        updated_input: Value,
    },
    Deny {
        /// Why the request was refused; shown to the agent.
        message: String,
        /// When true, the agent run is interrupted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interrupt: Option<bool>,
    },
}
