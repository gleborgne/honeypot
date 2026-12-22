//! The semantics of every tool live behind [`ToolBackend`]; the server only does transport,
//! auth and schema work. The engine implements this trait through an adapter.
//!
//! Doc comments on request structs and fields become the JSON schema descriptions shown to
//! the LLM, so they are written for the model and must stay in English.

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::identity::CallerIdentity;

/// Error a backend can return. It is shown to the calling agent as a tool error
/// (`isError: true`), so messages should be actionable.
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// The arguments were well-formed JSON but semantically wrong.
    #[error("invalid request: {0}")]
    Invalid(String),
    /// The caller is not allowed to do this right now.
    #[error("not allowed: {0}")]
    Forbidden(String),
    /// A referenced entity (agent, check, file...) does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// Anything else.
    #[error("{0}")]
    Failed(String),
}

pub type ToolResult<T> = Result<T, ToolError>;

// ---- ask_human ----------------------------------------------------------------------------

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

// ---- run_check -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunCheckRequest {
    /// Name of the check to run, as declared in the project configuration (e.g. `build`, `test`).
    pub check: String,
    /// Repository whose check to run. Omit to use your own repository.
    #[serde(default)]
    pub repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunCheckResponse {
    /// Whether the check succeeded.
    pub passed: bool,
    /// Process exit code, if the check ran a process to completion.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Captured output, possibly truncated to its most relevant part.
    pub output: String,
}

// ---- scratchpad ----------------------------------------------------------------------------

/// Which shared scratchpad to use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScratchpadScope {
    /// Temporary notes shared by the agents of this execution (default).
    #[default]
    Execution,
    /// Durable notes shared by every execution of the project.
    Project,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ScratchpadReadRequest {
    /// `execution` (default): notes of this execution. `project`: durable project notes.
    #[serde(default)]
    pub scope: ScratchpadScope,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScratchpadReadResponse {
    /// Full content of the scratchpad (Markdown); empty when nothing was written yet.
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScratchpadWriteRequest {
    /// `execution` (default): notes of this execution. `project`: durable project notes.
    #[serde(default)]
    pub scope: ScratchpadScope,
    /// Text to store (Markdown).
    pub content: String,
    /// Append to the scratchpad instead of replacing its whole content. Prefer appending.
    #[serde(default)]
    pub append: bool,
}

// ---- messaging -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SendMessageRequest {
    /// Id or name of the agent to message, as returned by `list_agents`.
    pub to: String,
    /// Message text.
    pub body: String,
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
    pub from: String,
    pub body: String,
    /// RFC 3339 timestamp.
    pub sent_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadMessagesResponse {
    pub messages: Vec<AgentMessage>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListAgentsRequest {}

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
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ListAgentsResponse {
    pub agents: Vec<AgentInfo>,
    /// Profiles you can give to `spawn_agent`.
    #[serde(default)]
    pub available_profiles: Vec<String>,
}

// ---- file claims ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClaimFileRequest {
    /// Path relative to the workspace root.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClaimFileResponse {
    /// True if you now hold the claim.
    pub granted: bool,
    /// Agent currently holding the claim when it was not granted.
    #[serde(default)]
    pub held_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReleaseFileRequest {
    /// Path relative to the workspace root.
    pub path: String,
}

// ---- agents created by agents ----------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnAgentRequest {
    /// Agent profile to launch: one of the `available_profiles` of `list_agents`.
    pub profile: String,
    /// Complete instructions for the new agent. It has no other context.
    pub task: String,
    /// Short name shown to the human (e.g. `query audit`).
    #[serde(default)]
    pub name: Option<String>,
    /// Short slug, unique among the agents you create (e.g. `query-audit`): calling again
    /// with the same key returns the existing agent instead of creating another one.
    #[serde(default)]
    pub key: Option<String>,
    /// Optional repository: the agent starts directly in that repository (or its worktree).
    #[serde(default)]
    pub repo: Option<String>,
    /// Where it works: `same` (default), the same files as you; `new`, its own copy of the
    /// code (a git worktree on its own branch) starting from your last commit; or the name
    /// of a worktree made with `create_worktree`.
    #[serde(default)]
    pub worktree: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnAgentResponse {
    pub agent_id: String,
    /// True when an agent with this `key` already existed: nothing was created.
    #[serde(default)]
    pub existing: bool,
    /// Named worktree it works in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Branch holding its commits: `git merge` it once the agent has finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateWorktreeRequest {
    /// Lowercase letters, digits and `-`, 24 characters at most. Unique in the task;
    /// calling again with the same name returns the same worktree.
    pub name: String,
    /// Repositories to copy. Default: all of yours.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Commit, branch or tag to start from. Default: your last commit.
    #[serde(default)]
    pub base: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateWorktreeResponse {
    pub name: String,
    /// Its branch, with the same name in every repository.
    pub branch: String,
    /// True when the worktree already existed: nothing was created.
    #[serde(default)]
    pub existing: bool,
    /// Folder of each repository, by repository name.
    pub repos: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadResultRequest {
    /// Id returned by `spawn_agent`.
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadResultResponse {
    /// `queued`, `running`, `asleep`, `succeeded` or `failed`.
    pub status: String,
    /// The agent's final report (or why it failed), once it has finished.
    #[serde(default)]
    pub result: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StopAgentRequest {
    /// Id of an agent you created, directly or through another agent.
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StopAgentResponse {
    /// Every agent that was stopped (empty when it had already finished).
    pub stopped: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WaitAgentRequest {
    /// Id returned by `spawn_agent`.
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WaitAgentResponse {
    /// Final status of the agent: `done`, `failed` or `cancelled`.
    pub status: String,
    /// The agent's final report, if any.
    #[serde(default)]
    pub result: Option<String>,
}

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

// ---- workstreams (tasks delegated to other projects) ---------------------------------------

/// When a workstream starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkstreamStartArg {
    /// Now (after the human approves the launch, unless the project launches on its own).
    #[default]
    Now,
    /// A follow-up: once THIS task's own run succeeds. Do not `wait_task` on it.
    AfterParent,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DelegateTaskRequest {
    /// Target project (folder name). It must be listed in `delegate_to` of your project.
    pub project: String,
    /// Short slug naming this workstream inside your task (e.g. `website`). Calling again
    /// with the same key never creates a duplicate: while the workstream runs, the new
    /// description is sent to its agents; once it is finished, pass `relaunch: true` to ask
    /// for a new run.
    pub key: String,
    /// Title of the child task.
    pub title: String,
    /// Complete, self-contained description: the child's agents only see this, the
    /// generated context (your task, branches and work directories, read-only) and `inputs`.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    /// Orchestration of the target project to run; default: the project's default one.
    #[serde(default)]
    pub orchestration: Option<String>,
    #[serde(default)]
    pub start: WorkstreamStartArg,
    /// Names of artifacts of YOUR execution to copy into the child execution (a snapshot).
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Ask for a new run of a finished workstream with the same key.
    #[serde(default)]
    pub relaunch: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct WaitTaskRequest {
    /// Keys (or task ids) to wait for; empty = every workstream that started `now`.
    #[serde(default)]
    pub tasks: Vec<String>,
    /// Return after this many seconds with the current state (`final: false`).
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct TaskStatusRequest {
    /// A key (or task id); omit for every workstream of your task.
    #[serde(default)]
    pub task: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageTaskRequest {
    /// Key (or task id) of the workstream.
    pub task: String,
    /// Message for the agents of its running execution.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportProgressRequest {
    /// One or two sentences: what is done, what comes next.
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskParentRequest {
    /// A technical question about the parent task's work (API shape, contract, branch).
    pub question: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnswerQuestionRequest {
    /// Question id, as listed by `task_status` / `wait_task`.
    pub id: String,
    pub answer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EscalateQuestionRequest {
    /// Question id, as listed by `task_status` / `wait_task`.
    pub id: String,
    /// What you know that may help the human answer.
    #[serde(default)]
    pub note: Option<String>,
}

/// Names of the workstream tools, answered by [`ToolBackend::workstream_tool`].
pub const WORKSTREAM_TOOLS: &[&str] = &[
    "delegate_task",
    "wait_task",
    "task_status",
    "message_task",
    "report_progress",
    "ask_parent",
    "answer_question",
    "escalate_question",
];

// --- concierge (spec §17) -------------------------------------------------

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

/// Generic acknowledgement for tools with no payload to return.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ack {
    pub ok: bool,
}

impl Ack {
    pub fn ok() -> Self {
        Self { ok: true }
    }
}

/// One method per MCP tool. Every method receives the verified identity of the caller.
///
/// Long-running methods (`ask_human`, `request_permission`, `wait_agent`, `run_check`) just
/// await. The server drops the future if the client disconnects, so implementations must be
/// cancellation-safe (use drop guards for any state they register).
#[async_trait]
pub trait ToolBackend: Send + Sync + 'static {
    async fn ask_human(
        &self,
        caller: &CallerIdentity,
        req: AskHumanRequest,
    ) -> ToolResult<AskHumanResponse>;
    async fn request_permission(
        &self,
        caller: &CallerIdentity,
        req: PermissionRequest,
    ) -> ToolResult<PermissionDecision>;
    async fn run_check(
        &self,
        caller: &CallerIdentity,
        req: RunCheckRequest,
    ) -> ToolResult<RunCheckResponse>;
    async fn scratchpad_read(
        &self,
        caller: &CallerIdentity,
        req: ScratchpadReadRequest,
    ) -> ToolResult<ScratchpadReadResponse>;
    async fn scratchpad_write(
        &self,
        caller: &CallerIdentity,
        req: ScratchpadWriteRequest,
    ) -> ToolResult<Ack>;
    async fn send_message(
        &self,
        caller: &CallerIdentity,
        req: SendMessageRequest,
    ) -> ToolResult<Ack>;
    async fn read_messages(
        &self,
        caller: &CallerIdentity,
        req: ReadMessagesRequest,
    ) -> ToolResult<ReadMessagesResponse>;
    async fn list_agents(
        &self,
        caller: &CallerIdentity,
        req: ListAgentsRequest,
    ) -> ToolResult<ListAgentsResponse>;
    async fn claim_file(
        &self,
        caller: &CallerIdentity,
        req: ClaimFileRequest,
    ) -> ToolResult<ClaimFileResponse>;
    async fn release_file(
        &self,
        caller: &CallerIdentity,
        req: ReleaseFileRequest,
    ) -> ToolResult<Ack>;
    async fn spawn_agent(
        &self,
        caller: &CallerIdentity,
        req: SpawnAgentRequest,
    ) -> ToolResult<SpawnAgentResponse>;
    async fn create_worktree(
        &self,
        caller: &CallerIdentity,
        req: CreateWorktreeRequest,
    ) -> ToolResult<CreateWorktreeResponse>;
    async fn wait_agent(
        &self,
        caller: &CallerIdentity,
        req: WaitAgentRequest,
    ) -> ToolResult<WaitAgentResponse>;
    async fn read_result(
        &self,
        caller: &CallerIdentity,
        req: ReadResultRequest,
    ) -> ToolResult<ReadResultResponse>;
    async fn stop_agent(
        &self,
        caller: &CallerIdentity,
        req: StopAgentRequest,
    ) -> ToolResult<StopAgentResponse>;
    async fn complete_step(
        &self,
        caller: &CallerIdentity,
        req: CompleteStepRequest,
    ) -> ToolResult<Ack>;
    async fn write_artifact(
        &self,
        caller: &CallerIdentity,
        req: WriteArtifactRequest,
    ) -> ToolResult<Ack>;
    async fn submit_verdict(
        &self,
        caller: &CallerIdentity,
        req: SubmitVerdictRequest,
    ) -> ToolResult<Ack>;
    async fn propose_task(
        &self,
        caller: &CallerIdentity,
        req: ProposeTaskRequest,
    ) -> ToolResult<ProposeTaskResponse>;

    /// A workstream tool ([`WORKSTREAM_TOOLS`]), with its arguments already checked
    /// against the request type. Returns its JSON result.
    async fn workstream_tool(
        &self,
        caller: &CallerIdentity,
        name: &str,
        args: Value,
    ) -> ToolResult<Value> {
        let _ = (caller, args);
        Err(ToolError::NotFound(format!("{name} is not available")))
    }

    /// A concierge tool ([`CONCIERGE_TOOLS`]), with its arguments already checked against
    /// the request type. Only called for [`crate::Role::Concierge`].
    async fn concierge_tool(
        &self,
        caller: &CallerIdentity,
        name: &str,
        args: Value,
    ) -> ToolResult<Value> {
        let _ = (caller, args);
        Err(ToolError::NotFound(format!("{name} is not available")))
    }
}
