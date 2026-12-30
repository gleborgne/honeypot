//! Requests and tool lists of the concierges (spec §17).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct OverviewRequest {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TaskDigestRequest {
    /// Project id, as given by `overview`.
    pub project: String,
    /// Task id, as given by `overview`.
    pub task: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadArtifactRequest {
    /// Execution id, as given by `overview` or `task_digest`.
    pub execution: String,
    /// Artifact name, e.g. `summary.md`.
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadLogExcerptRequest {
    /// Execution id, as given by `overview` or `task_digest`.
    pub execution: String,
    /// How many of the last journal entries to return (capped).
    #[serde(default)]
    pub last_n: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct NotebookReadRequest {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NotebookWriteRequest {
    /// The whole new notebook (Markdown, about 8 KB at most). Replaces the old one.
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PostNoteRequest {
    /// Kind of note. Only `digest` is accepted.
    pub kind: String,
    /// The note, in Markdown (about 4 KB at most).
    pub text: String,
}

/// `message_agent`, for the concierge of a task.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageAgentRequest {
    /// The agent, as the state of the task names it (`r1/dev-2`).
    pub agent: String,
    /// What to tell it. It reads this and nothing else: make it complete.
    pub text: String,
    /// The messages of the user this hands over, as the news name them (`M1`). Needed when
    /// the news have several items; `[]` for none.
    #[serde(default)]
    pub messages: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnswerQuestionRequest {
    /// The question, as the state of the task names it (`Q1`).
    pub question: String,
    /// The answer the agent receives.
    pub text: String,
    /// Where the answer is written: `description` (description or success criteria),
    /// `document`, or `human` (a message or an answer of the user).
    pub source: String,
    /// Name of the document, for the source `document`.
    #[serde(default)]
    pub document: Option<String>,
    /// The passage of the source that gives the answer, copied word for word. HoneyPot
    /// refuses the answer when it does not find it there.
    pub quote: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LeaveToHumanRequest {
    /// The question, as the state of the task names it (`Q1`).
    pub question: String,
}

/// `reply`, for the concierge of a task.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReplyRequest {
    /// What the user reads in the thread of the task (short Markdown).
    pub text: String,
    /// The messages of the user this answers in full, as the news name them (`M1`). Needed
    /// when the news have several items; `[]` for none.
    #[serde(default)]
    pub messages: Option<Vec<String>>,
}

/// Every tool of the concierge of a task ([`crate::Role::TaskConcierge`]). It shares the
/// first three names with other roles; the others are its own ([`TASK_CONCIERGE_ONLY`]).
pub const TASK_CONCIERGE_TOOLS: &[&str] = &[
    "read_document",
    "read_result",
    "notebook_write",
    "edit_summary",
    "message_agent",
    "answer_question",
    "leave_to_human",
    "reply",
];

/// Tools no other role sees.
pub const TASK_CONCIERGE_ONLY: &[&str] = &[
    "edit_summary",
    "message_agent",
    "answer_question",
    "leave_to_human",
    "reply",
];

/// Tools of the concierge role only: refused for every other role, and the concierge sees
/// nothing else (except the permission prompt, always denied).
pub const CONCIERGE_TOOLS: &[&str] = &[
    "overview",
    "task_digest",
    "read_artifact",
    "read_log_excerpt",
    "notebook_read",
    "notebook_write",
    "post_note",
];
