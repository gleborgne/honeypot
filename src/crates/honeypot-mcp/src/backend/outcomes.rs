//! What a step hands back: completion, artifacts, verdicts and proposed tasks.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::PublishedDocument;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CompleteStepRequest {
    /// Short summary of what the step accomplished.
    pub summary: String,
}

// ---- artifacts, verdicts, tasks -------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteArtifactRequest {
    /// Artifact name as declared by the step (e.g. `plan`, `report`).
    pub name: String,
    /// Full artifact content (Markdown unless the step says otherwise).
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    Approve,
    RequestChanges,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SubmitVerdictRequest {
    /// Your decision.
    pub verdict: VerdictKind,
    /// Justification; for `request_changes`, the concrete changes required.
    pub comments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProposeTaskRequest {
    /// Short title of the follow-up task.
    pub title: String,
    /// What should be done and why.
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProposeTaskResponse {
    pub task_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteArtifactResponse {
    pub ok: bool,
    /// The document of the task it became (Markdown and prose).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<PublishedDocument>,
    /// Under which name, when it is not the one the agent gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why it did not become one. The artifact itself is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}
