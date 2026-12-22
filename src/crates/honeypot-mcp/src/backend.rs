//! The semantics of every tool live behind [`ToolBackend`]; the server only does transport,
//! auth and schema work. The engine implements this trait through an adapter.
//!
//! Doc comments on request structs and fields become the JSON schema descriptions shown to
//! the LLM, so they are written for the model and must stay in English.

use async_trait::async_trait;
use honeypot_core::{DocumentKind, ItemStatus};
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

// ---- documents and notes -------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PublishDocumentRequest {
    /// Short name, unique in the task: lowercase letters, digits and `-` (e.g. `cache-audit`).
    /// The same name again publishes a new version.
    pub name: String,
    /// `audit`, `plan` (what will be done), `report` (what was done) or `other`.
    #[serde(default)]
    pub kind: DocumentKind,
    pub title: String,
    /// One or two sentences for somebody who will not read the text: the conclusion first.
    pub summary: String,
    /// Markdown file to publish, in one of your folders. Prefer it to `content`.
    #[serde(default)]
    pub path: Option<String>,
    /// The Markdown text itself, when it is not in a file.
    #[serde(default)]
    pub content: Option<String>,
    /// The points somebody has to handle, if any. The heading of each one in the text starts
    /// with its id (`### F1 — Slow query`). Items already declared keep their status.
    #[serde(default)]
    pub items: Vec<DocumentItem>,
    /// Version you read before writing this one. Needed when the human wrote the last one.
    #[serde(default)]
    pub based_on: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocumentItem {
    /// Short id, unique in the document (e.g. `F1`).
    pub id: String,
    /// One line.
    pub title: String,
    /// For example `high`, `medium`, `low`.
    #[serde(default)]
    pub severity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PublishedDocument {
    pub name: String,
    pub version: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReadDocumentRequest {
    /// Name of the document. Omit it to list the documents of the task.
    #[serde(default)]
    pub name: Option<String>,
    /// Only the section with this heading.
    #[serde(default)]
    pub section: Option<String>,
    /// Only this item (`F1`): its section, its status and what was said about it.
    #[serde(default)]
    pub item: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateItemRequest {
    /// `<document>#<item>`, e.g. `cache-audit#F1`.
    pub item: String,
    /// `doing`, `done`, `verified` (you checked the work of another agent), `dropped`, or
    /// `todo` to reopen it.
    pub status: ItemStatus,
    /// The proof for `done` (commit, test, file), the reason for `dropped` and `todo`.
    #[serde(default)]
    pub note: Option<String>,
}

/// Who can read a note.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteScope {
    /// The agents of this task (default). Deleted with it.
    #[default]
    Task,
    /// Every task of the project, now and later. Only for what stays true.
    Project,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteNoteRequest {
    /// Short name of the subject (e.g. `cache`). The note is added at its end.
    pub topic: String,
    /// The note (Markdown), short and factual.
    pub text: String,
    #[serde(default)]
    pub scope: NoteScope,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReadNotesRequest {
    /// Omit it to get every note, or the list of topics when there is a lot.
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub scope: NoteScope,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadNotesResponse {
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportProgressRequest {
    /// Number of the step you are starting, from 1.
    pub current: u32,
    /// What this step is, in a few words.
    #[serde(default)]
    pub step: Option<String>,
    /// Number of steps, when you know it.
    #[serde(default)]
    pub total: Option<u32>,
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
    /// Where it is in its work: `2/5: fix the cache`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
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
    /// Items of the documents of the task it is in charge of (e.g. `cache-audit#F1`): they
    /// become `doing`, and the agent is told to report on each one.
    #[serde(default)]
    pub items: Vec<String>,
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
    /// Branch holding its commits: `integrate_worktree` merges it once the agent has finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Set when other agents already work in the same files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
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
pub struct IntegrateWorktreeRequest {
    /// Name of the worktree (`worktree` in the result of `spawn_agent`).
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IntegrateWorktreeResponse {
    /// True: everything is merged and the worktree is gone.
    pub integrated: bool,
    /// What to do when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// By repository name.
    pub repos: std::collections::BTreeMap<String, MergedRepo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergedRepo {
    /// `merged`, `up_to_date` or `conflict` (nothing changed in this repository).
    pub outcome: String,
    /// The commit you are on now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// Files changed on both sides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadResultRequest {
    /// Id returned by `spawn_agent` or `start_run`.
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
    /// Id of an agent you created, directly or through another agent, or of a run you started.
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StopAgentResponse {
    /// Every agent that was stopped (empty when it had already finished).
    pub stopped: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WaitAgentRequest {
    /// Id returned by `spawn_agent` or `start_run`.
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

// ---- runs started by supervisors -----------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartRunRequest {
    /// Short slug naming the run (e.g. `website`), unique in your own run: calling again with
    /// the same key returns the same run, or a new one if it had failed.
    pub key: String,
    /// Complete instructions for the run. Its agents have no other context, except `inputs`.
    pub prompt: String,
    /// Title shown to the human. Default: the key.
    #[serde(default)]
    pub title: Option<String>,
    /// Orchestration to run. Default: the usual one of the project.
    #[serde(default)]
    pub orchestration: Option<String>,
    /// Another project linked to the task. Default: yours.
    #[serde(default)]
    pub project: Option<String>,
    /// Repositories the run works in. Default: yours, or all of those of `project`.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Names of artifacts of YOUR run to copy into the new one.
    #[serde(default)]
    pub inputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartRunResponse {
    /// Id of the run: give it to `wait_agent`, `read_result`, `stop_agent` or `send_message`
    /// like the id of an agent.
    pub run_id: String,
    pub orchestration: String,
    /// Branch holding its commits, in every repository: `git merge` it once the run is over.
    pub branch: String,
    /// True when a run with this `key` already existed: nothing was started.
    #[serde(default)]
    pub existing: bool,
}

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

/// `message_agent`, for the concierge of a task.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageAgentRequest {
    /// The agent, as the state of the task names it (`r1/dev-2`).
    pub agent: String,
    /// What to tell it. It reads this and nothing else: make it complete.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnswerQuestionRequest {
    /// The question, as the state of the task names it (`Q1`).
    pub question: String,
    /// The answer the agent receives.
    pub text: String,
    /// Where the answer is written: `description` (description or success criteria),
    /// `document`, or `human` (a message or an answer of the human).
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
    /// What the human reads in the thread of the task (short Markdown).
    pub text: String,
}

/// Every tool of the concierge of a task ([`crate::Role::TaskConcierge`]). It shares the
/// first three names with other roles; the others are its own ([`TASK_CONCIERGE_ONLY`]).
pub const TASK_CONCIERGE_TOOLS: &[&str] = &[
    "read_document",
    "read_result",
    "notebook_write",
    "message_agent",
    "answer_question",
    "leave_to_human",
    "reply",
];

/// Tools no other role sees.
pub const TASK_CONCIERGE_ONLY: &[&str] = &[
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

/// Generic acknowledgement for tools with no payload to return.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ack {
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteArtifactResponse {
    pub ok: bool,
    /// The document of the task it became (Markdown artifacts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<PublishedDocument>,
    /// Why it did not become one. The artifact itself is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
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
    async fn publish_document(
        &self,
        caller: &CallerIdentity,
        req: PublishDocumentRequest,
    ) -> ToolResult<PublishedDocument>;
    /// The list of the documents, or one of them (whole or in part).
    async fn read_document(
        &self,
        caller: &CallerIdentity,
        req: ReadDocumentRequest,
    ) -> ToolResult<Value>;
    async fn update_item(&self, caller: &CallerIdentity, req: UpdateItemRequest)
    -> ToolResult<Ack>;
    async fn write_note(&self, caller: &CallerIdentity, req: WriteNoteRequest) -> ToolResult<Ack>;
    async fn read_notes(
        &self,
        caller: &CallerIdentity,
        req: ReadNotesRequest,
    ) -> ToolResult<ReadNotesResponse>;
    async fn report_progress(
        &self,
        caller: &CallerIdentity,
        req: ReportProgressRequest,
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
    async fn integrate_worktree(
        &self,
        caller: &CallerIdentity,
        req: IntegrateWorktreeRequest,
    ) -> ToolResult<IntegrateWorktreeResponse>;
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
    ) -> ToolResult<WriteArtifactResponse>;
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

    async fn start_run(
        &self,
        caller: &CallerIdentity,
        req: StartRunRequest,
    ) -> ToolResult<StartRunResponse>;

    /// A concierge tool ([`CONCIERGE_TOOLS`]), with its arguments already checked against
    /// the request type. Also every tool of [`crate::Role::TaskConcierge`]
    /// ([`TASK_CONCIERGE_TOOLS`]).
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
