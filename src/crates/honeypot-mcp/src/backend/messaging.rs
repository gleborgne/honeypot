//! Messages between agents, and the list of agents.

use honeypot_core::HarnessKind;
use honeypot_core::models::HarnessModels;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SendMessageRequest {
    /// Id of the agent to message, as returned by `list_agents`. A name works too when only
    /// one agent has it. For an agent of another run or of another task of your projects: its
    /// address, `dev-1 of <run>`, as given by `read_task` or by the `from` of a message. The id
    /// of a run, or of a task, reaches the agents in charge there.
    pub to: String,
    /// Message text.
    pub body: String,
    /// True when you need an answer or an action: the agent is woken up if it sleeps, and does
    /// not finish without having received your message. An agent you created that has finished
    /// works again, with all it knows. Leave it out for mere news.
    #[serde(default)]
    pub needs_reply: bool,
    /// Id of the request this message answers.
    #[serde(default)]
    pub reply_to: Option<String>,
    /// Wait for the answer, this many seconds (120 at most). Use it when you cannot go on, or
    /// would finish, without the answer.
    #[serde(default)]
    pub wait_seconds: Option<u32>,
    /// Go on working, and be told if no answer came after this many seconds. The answer may
    /// still come later.
    #[serde(default)]
    pub reply_within: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SendMessageResponse {
    pub ok: bool,
    /// Id of your message: the answer has it in `reply_to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The answer, when you waited for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<AgentMessage>,
    /// You waited and no answer came. It may still come later. Go on without it, or ask the
    /// human if only they can decide.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unanswered: bool,
    /// What to know and to do next, when the agent had finished: it works again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadMessagesRequest {
    /// Only return messages not yet read (default true).
    #[serde(default = "default_true")]
    pub unread_only: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentMessage {
    #[serde(default)]
    pub id: String,
    pub from: String,
    pub body: String,
    /// RFC 3339 timestamp.
    pub sent_at: String,
    /// It expects an answer or an action: answer with its `id` in `reply_to`.
    #[serde(default)]
    pub needs_reply: bool,
    /// The request of yours it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadMessagesResponse {
    pub messages: Vec<AgentMessage>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListAgentsRequest {
    /// One of the `available_harnesses`: also give the models it offers here, with their effort
    /// levels. It takes a few seconds: ask once, before you choose a model.
    #[serde(default)]
    pub models_of: Option<HarnessKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub role: String,
    /// Current state: `queued`, `running`, `asleep` (waiting for its own agents),
    /// `succeeded` or `failed`.
    pub status: String,
    /// Id of the agent that created it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Short name its parent gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Named worktree it works in. Absent: the files of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Where it is in its work: `2/5: fix the cache`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
}

/// A profile, and what it runs on.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentProfile {
    pub name: String,
    pub harness: HarnessKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ListAgentsResponse {
    /// Your own address: the agents of the other runs and tasks write to you with it. In your
    /// run, the part before `of` is enough.
    pub you: String,
    /// Id of your task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    pub agents: Vec<AgentInfo>,
    /// Profiles you can give to `spawn_agent`.
    #[serde(default)]
    pub available_profiles: Vec<AgentProfile>,
    /// Harnesses you can give to `spawn_agent` instead of that of the profile. Empty: you
    /// cannot choose.
    #[serde(default)]
    pub available_harnesses: Vec<HarnessKind>,
    /// What the harness of `models_of` offers: the `id` of a model is the `model` of
    /// `spawn_agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<HarnessModels>,
}
