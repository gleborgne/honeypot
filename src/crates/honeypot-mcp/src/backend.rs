//! The semantics of every tool live behind [`ToolBackend`]; the server only does transport,
//! auth and schema work. The engine implements this trait through an adapter.
//!
//! Doc comments on request structs and fields become the JSON schema descriptions shown to
//! the LLM, so they are written for the model and must stay in English.

mod agents;
mod concierge;
mod documents;
mod human;
mod messaging;
mod outcomes;
mod tasks;
mod workspace;

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::identity::CallerIdentity;

pub use agents::*;
pub use concierge::*;
pub use documents::*;
pub use human::*;
pub use messaging::*;
pub use outcomes::*;
pub use tasks::*;
pub use workspace::*;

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

/// Generic acknowledgement for tools with no payload to return.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ack {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Ack {
    pub fn ok() -> Self {
        Self {
            ok: true,
            note: None,
        }
    }
}

/// One method per MCP tool. Every method receives the verified identity of the caller.
///
/// Long-running methods (`ask_human`, `request_permission`, `wait_agent`, `run_check`) just
/// await. The server drops the future if the client disconnects, so implementations must be
/// cancellation-safe (use drop guards for any state they register).
#[async_trait]
pub trait ToolBackend: Send + Sync + 'static {
    /// What other agents wrote to the caller and it has not received yet, as a text for it.
    /// The server joins it to the answer of a tool; it counts as received.
    fn mail_for(&self, _caller: &CallerIdentity) -> Option<String> {
        None
    }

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
    async fn update_items(
        &self,
        caller: &CallerIdentity,
        req: UpdateItemsRequest,
    ) -> ToolResult<UpdateItemsResponse>;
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
    ) -> ToolResult<SendMessageResponse>;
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
    /// The short hand-back of an agent to the one that created it.
    async fn submit_result(
        &self,
        caller: &CallerIdentity,
        req: SubmitResultRequest,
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
    /// The tools on the tasks and the settings.
    async fn task_call(&self, caller: &CallerIdentity, call: TaskCall) -> ToolResult<Value>;

    /// Adds a point to a task. For the chats only.
    async fn add_point(&self, caller: &CallerIdentity, req: AddPointRequest) -> ToolResult<Value> {
        let _ = (caller, req);
        Err(ToolError::NotFound("add_point is not available".to_owned()))
    }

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
