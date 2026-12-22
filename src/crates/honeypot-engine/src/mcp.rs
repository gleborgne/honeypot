//! Bridge between the internal MCP server (`honeypot-mcp`) and [`EngineTools`].
//!
//! # Why here
//!
//! `honeypot-engine` depends on `honeypot-mcp`, never the reverse. The MCP crate
//! stays a transport (HTTP, JSON-RPC, tokens, tool catalogue) that knows nothing
//! about executions; the engine owns the tool semantics *and* the session
//! lifecycle: it is the one that must register a token when it starts an agent
//! session and revoke it when the session ends. Putting the adapter in the engine
//! keeps the graph acyclic without a third crate the engine would depend on anyway.
//!
//! # Mapping
//!
//! - [`CallerIdentity`] → [`Caller`]: `execution` and `agent` (the run id). The
//!   engine re-checks the role from its own registry of live agents.
//! - Errors: [`ToolErrorCode`] `NotFound`/`Forbidden`/`InvalidInput` →
//!   `NotFound`/`Forbidden`/`Invalid`; `Refused` and `Internal` → `Failed`
//!   (see [`to_mcp_error`], [`from_mcp_error`]).
//! - `request_permission` returns Claude Code's permission-prompt shape:
//!   `{"behavior":"allow","updatedInput":<input>}` / `{"behavior":"deny","message":…}`.

use std::sync::{Arc, Mutex, Weak};

use async_trait::async_trait;
use honeypot_core::{ExecutionId, HumanAnswer, ItemSpec, PermissionDecision, Progress};
use honeypot_mcp::{
    Ack, AgentInfo as McpAgentInfo, AgentMessage, AskHumanRequest, AskHumanResponse,
    CallerIdentity, ClaimFileRequest, ClaimFileResponse, CompleteStepRequest,
    CreateWorktreeRequest, CreateWorktreeResponse, IntegrateWorktreeRequest,
    IntegrateWorktreeResponse, ListAgentsRequest, ListAgentsResponse, McpServerHandle, MergedRepo,
    NoteScope as McpNoteScope, PermissionDecision as McpDecision, PermissionRequest,
    ProposeTaskRequest, ProposeTaskResponse, PublishDocumentRequest, PublishedDocument,
    ReadDocumentRequest, ReadMessagesRequest, ReadMessagesResponse, ReadNotesRequest,
    ReadNotesResponse, ReadResultRequest, ReadResultResponse, ReleaseFileRequest,
    ReportProgressRequest, Role as McpRole, RunCheckRequest, RunCheckResponse, SendMessageRequest,
    SessionRegistry, SpawnAgentRequest, SpawnAgentResponse, StartRunRequest, StartRunResponse,
    StopAgentRequest, StopAgentResponse, SubmitVerdictRequest, ToolBackend,
    ToolError as McpToolError, ToolResult, UpdateItemRequest, VerdictKind, WaitAgentRequest,
    WaitAgentResponse, WriteArtifactRequest, WriteArtifactResponse, WriteNoteRequest,
};

use crate::documents::Published;
use crate::execution::ctx::Services;
use crate::notes::NoteScope;
use crate::tools::{
    AgentId, AgentStatus, Caller, EngineTools, RepoMerge, Role, ToolError, ToolErrorCode,
    ToolRequest, ToolResponse, Verdict,
};

/// Message given to an agent whose permission request is denied.
pub const PERMISSION_DENIED_MESSAGE: &str =
    "Permission denied by HoneyPot (agent policy or human decision).";

/// The MCP server the engine runs, and its session registry.
pub(crate) struct McpLink {
    pub registry: SessionRegistry,
    pub url: String,
    pub handle: Mutex<Option<McpServerHandle>>,
}

/// The engine role, as the MCP server sees it (supervisor-only tools).
pub fn mcp_role(role: Role) -> McpRole {
    match role {
        Role::Supervisor => McpRole::Supervisor,
        Role::StepAgent | Role::SubAgent => McpRole::Agent,
    }
}

/// The engine caller behind an MCP identity.
pub fn caller_of(identity: &CallerIdentity) -> Caller {
    Caller {
        execution: ExecutionId::from(identity.execution.clone()),
        agent: AgentId::from(identity.agent.clone()),
    }
}

pub fn to_mcp_error(e: ToolError) -> McpToolError {
    match e.code {
        ToolErrorCode::NotFound => McpToolError::NotFound(e.message),
        ToolErrorCode::Forbidden => McpToolError::Forbidden(e.message),
        ToolErrorCode::InvalidInput => McpToolError::Invalid(e.message),
        ToolErrorCode::Refused => McpToolError::Failed(format!("refused: {}", e.message)),
        ToolErrorCode::Internal => McpToolError::Failed(e.message),
    }
}

pub fn from_mcp_error(e: &McpToolError) -> ToolError {
    match e {
        McpToolError::NotFound(m) => ToolError::new(ToolErrorCode::NotFound, m.clone()),
        McpToolError::Forbidden(m) => ToolError::new(ToolErrorCode::Forbidden, m.clone()),
        McpToolError::Invalid(m) => ToolError::new(ToolErrorCode::InvalidInput, m.clone()),
        McpToolError::Failed(m) => ToolError::new(ToolErrorCode::Internal, m.clone()),
    }
}

/// A human answer as the text an agent reads.
pub fn answer_text(answer: &HumanAnswer) -> String {
    match answer {
        HumanAnswer::Reply { text } => text.clone(),
        HumanAnswer::Approve { comment: None } => "approved".to_owned(),
        HumanAnswer::Approve { comment: Some(c) } => format!("approved: {c}"),
        HumanAnswer::Reject { feedback } => format!("rejected: {feedback}"),
        HumanAnswer::Retry => "retry".to_owned(),
        HumanAnswer::Skip => "skip".to_owned(),
        HumanAnswer::Abort => "abort".to_owned(),
    }
}

fn unexpected(response: &ToolResponse) -> McpToolError {
    McpToolError::Failed(format!("unexpected engine response: {response:?}"))
}

fn status_name(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Queued => "queued",
        AgentStatus::Running => "running",
        AgentStatus::Asleep => "asleep",
        AgentStatus::Succeeded => "succeeded",
        AgentStatus::Failed => "failed",
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::StepAgent => "step_agent",
        Role::Supervisor => "supervisor",
        Role::SubAgent => "sub_agent",
    }
}

enum Target {
    Tools(EngineTools),
    /// Used by the engine's own server: no reference cycle with the server handle
    /// the engine services hold.
    Services(Weak<Services>),
}

/// [`ToolBackend`] over [`EngineTools`]: give it to [`honeypot_mcp::McpServer`].
pub struct McpBackend {
    target: Target,
}

impl std::fmt::Debug for McpBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpBackend").finish_non_exhaustive()
    }
}

impl McpBackend {
    pub fn new(tools: EngineTools) -> Self {
        Self {
            target: Target::Tools(tools),
        }
    }

    pub(crate) fn weak(services: Weak<Services>) -> Self {
        Self {
            target: Target::Services(services),
        }
    }

    fn tools(&self) -> ToolResult<EngineTools> {
        match &self.target {
            Target::Tools(tools) => Ok(tools.clone()),
            Target::Services(weak) => weak
                .upgrade()
                .map(EngineTools::new)
                .ok_or_else(|| McpToolError::Failed("the engine is shut down".to_owned())),
        }
    }

    fn services(&self) -> ToolResult<Arc<Services>> {
        match &self.target {
            Target::Tools(tools) => Ok(tools.services()),
            Target::Services(weak) => weak
                .upgrade()
                .ok_or_else(|| McpToolError::Failed("the engine is shut down".to_owned())),
        }
    }

    async fn call(
        &self,
        caller: &CallerIdentity,
        request: ToolRequest,
    ) -> ToolResult<ToolResponse> {
        self.tools()?
            .call(&caller_of(caller), request)
            .await
            .map_err(to_mcp_error)
    }

    async fn call_ack(&self, caller: &CallerIdentity, request: ToolRequest) -> ToolResult<Ack> {
        self.call(caller, request).await.map(|_| Ack::ok())
    }
}

fn published(document: Published) -> PublishedDocument {
    PublishedDocument {
        name: document.name,
        version: document.version,
    }
}

fn note_scope(scope: McpNoteScope) -> NoteScope {
    match scope {
        McpNoteScope::Task => NoteScope::Task,
        McpNoteScope::Project => NoteScope::Project,
    }
}

/// `2/5: fix the cache`.
fn progress_line(progress: &Progress) -> String {
    let mut out = progress.current.to_string();
    if let Some(total) = progress.total {
        out.push_str(&format!("/{total}"));
    }
    if let Some(step) = &progress.step {
        out.push_str(&format!(": {step}"));
    }
    out
}

#[async_trait]
impl ToolBackend for McpBackend {
    async fn ask_human(
        &self,
        caller: &CallerIdentity,
        req: AskHumanRequest,
    ) -> ToolResult<AskHumanResponse> {
        let mut question = req.question;
        if let Some(context) = req.context.filter(|c| !c.trim().is_empty()) {
            question.push_str(&format!("\n\nContext: {context}"));
        }
        if !req.options.is_empty() {
            question.push_str("\n\nOptions:");
            for option in &req.options {
                question.push_str(&format!("\n- {option}"));
            }
        }
        match self
            .call(caller, ToolRequest::AskHuman { question })
            .await?
        {
            ToolResponse::HumanAnswer { answer } => Ok(AskHumanResponse {
                answer: answer_text(&answer),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn request_permission(
        &self,
        caller: &CallerIdentity,
        req: PermissionRequest,
    ) -> ToolResult<McpDecision> {
        if caller.role == McpRole::Concierge {
            // The concierge needs no permission (spec §17): denied, never shown to the human.
            return Ok(McpDecision::Deny {
                message: PERMISSION_DENIED_MESSAGE.to_owned(),
                interrupt: None,
            });
        }
        if caller.role == McpRole::Chat {
            // Free chats (§9) have no execution: their own runtime decides.
            let services = self.services()?;
            let decision = crate::chat::mcp_permission(
                &services,
                &caller.execution,
                &req.tool_name,
                req.input.clone(),
            )
            .await
            .map_err(|e| McpToolError::NotFound(e.to_string()))?;
            return Ok(match decision {
                PermissionDecision::AllowOnce
                | PermissionDecision::AllowAlwaysProject
                | PermissionDecision::AllowAlwaysAgent => McpDecision::Allow {
                    updated_input: req.input,
                },
                PermissionDecision::Deny => McpDecision::Deny {
                    message: PERMISSION_DENIED_MESSAGE.to_owned(),
                    interrupt: None,
                },
            });
        }
        let request = ToolRequest::RequestPermission {
            tool: req.tool_name,
            input: req.input.clone(),
        };
        match self.call(caller, request).await? {
            ToolResponse::Permission {
                decision:
                    PermissionDecision::AllowOnce
                    | PermissionDecision::AllowAlwaysProject
                    | PermissionDecision::AllowAlwaysAgent,
            } => Ok(McpDecision::Allow {
                updated_input: req.input,
            }),
            ToolResponse::Permission {
                decision: PermissionDecision::Deny,
            } => Ok(McpDecision::Deny {
                message: PERMISSION_DENIED_MESSAGE.to_owned(),
                interrupt: None,
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn run_check(
        &self,
        caller: &CallerIdentity,
        req: RunCheckRequest,
    ) -> ToolResult<RunCheckResponse> {
        let request = ToolRequest::RunCheck {
            repo: req.repo,
            check: req.check,
        };
        match self.call(caller, request).await? {
            ToolResponse::Check(result) => Ok(RunCheckResponse {
                passed: result.success,
                exit_code: result.exit_code,
                output: result.output,
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn publish_document(
        &self,
        caller: &CallerIdentity,
        req: PublishDocumentRequest,
    ) -> ToolResult<PublishedDocument> {
        let request = ToolRequest::PublishDocument {
            name: req.name,
            kind: req.kind,
            title: req.title,
            summary: req.summary,
            content: req.content,
            path: req.path,
            items: req
                .items
                .into_iter()
                .map(|i| ItemSpec {
                    id: i.id,
                    title: i.title,
                    severity: i.severity,
                })
                .collect(),
            based_on: req.based_on,
        };
        match self.call(caller, request).await? {
            ToolResponse::Published(document) => Ok(published(document)),
            other => Err(unexpected(&other)),
        }
    }

    async fn read_document(
        &self,
        caller: &CallerIdentity,
        req: ReadDocumentRequest,
    ) -> ToolResult<serde_json::Value> {
        let request = ToolRequest::ReadDocument {
            name: req.name,
            section: req.section,
            item: req.item,
        };
        let json = match self.call(caller, request).await? {
            ToolResponse::Documents { documents } => {
                serde_json::to_value(documents).map(|d| serde_json::json!({ "documents": d }))
            }
            ToolResponse::Document(excerpt) => serde_json::to_value(excerpt),
            other => return Err(unexpected(&other)),
        };
        json.map_err(|e| McpToolError::Failed(e.to_string()))
    }

    async fn update_item(
        &self,
        caller: &CallerIdentity,
        req: UpdateItemRequest,
    ) -> ToolResult<Ack> {
        let request = ToolRequest::UpdateItem {
            item: req.item,
            status: req.status,
            note: req.note,
        };
        self.call_ack(caller, request).await
    }

    async fn write_note(&self, caller: &CallerIdentity, req: WriteNoteRequest) -> ToolResult<Ack> {
        let request = ToolRequest::WriteNote {
            topic: req.topic,
            text: req.text,
            scope: note_scope(req.scope),
        };
        self.call_ack(caller, request).await
    }

    async fn read_notes(
        &self,
        caller: &CallerIdentity,
        req: ReadNotesRequest,
    ) -> ToolResult<ReadNotesResponse> {
        let request = ToolRequest::ReadNotes {
            topic: req.topic,
            scope: note_scope(req.scope),
        };
        match self.call(caller, request).await? {
            ToolResponse::Notes { content } => Ok(ReadNotesResponse { content }),
            other => Err(unexpected(&other)),
        }
    }

    async fn report_progress(
        &self,
        caller: &CallerIdentity,
        req: ReportProgressRequest,
    ) -> ToolResult<Ack> {
        let request = ToolRequest::ReportProgress {
            current: req.current,
            step: req.step,
            total: req.total,
        };
        self.call_ack(caller, request).await
    }

    async fn send_message(
        &self,
        caller: &CallerIdentity,
        req: SendMessageRequest,
    ) -> ToolResult<Ack> {
        let request = ToolRequest::SendMessage {
            to: req.to,
            text: req.body,
        };
        self.call_ack(caller, request).await
    }

    /// The engine keeps no timestamp per message: `sent_at` is the time of reading.
    /// Messages are consumed when read, so `unread_only` is always honoured.
    async fn read_messages(
        &self,
        caller: &CallerIdentity,
        _req: ReadMessagesRequest,
    ) -> ToolResult<ReadMessagesResponse> {
        match self.call(caller, ToolRequest::ReadMessages).await? {
            ToolResponse::Messages { messages } => {
                let now = jiff::Timestamp::now().to_string();
                Ok(ReadMessagesResponse {
                    messages: messages
                        .into_iter()
                        .map(|m| AgentMessage {
                            from: m.from.to_string(),
                            body: m.text,
                            sent_at: now.clone(),
                        })
                        .collect(),
                })
            }
            other => Err(unexpected(&other)),
        }
    }

    async fn list_agents(
        &self,
        caller: &CallerIdentity,
        _req: ListAgentsRequest,
    ) -> ToolResult<ListAgentsResponse> {
        match self.call(caller, ToolRequest::ListAgents).await? {
            ToolResponse::Agents { agents, available } => Ok(ListAgentsResponse {
                available_profiles: available,
                agents: agents
                    .into_iter()
                    .map(|a| McpAgentInfo {
                        id: a.id.to_string(),
                        name: a.name,
                        role: role_name(a.role).to_owned(),
                        status: status_name(a.status).to_owned(),
                        parent: a.parent.map(|p| p.to_string()),
                        label: a.label,
                        worktree: a.worktree,
                        progress: a.progress.as_ref().map(progress_line),
                    })
                    .collect(),
            }),
            other => Err(unexpected(&other)),
        }
    }

    /// Claims are advisory in the engine: `granted` is false when another agent
    /// already announced the file (the claim is still recorded).
    async fn claim_file(
        &self,
        caller: &CallerIdentity,
        req: ClaimFileRequest,
    ) -> ToolResult<ClaimFileResponse> {
        match self
            .call(caller, ToolRequest::ClaimFile { path: req.path })
            .await?
        {
            ToolResponse::Claimed { also_claimed_by } => Ok(ClaimFileResponse {
                granted: also_claimed_by.is_empty(),
                held_by: also_claimed_by.first().map(ToString::to_string),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn release_file(
        &self,
        caller: &CallerIdentity,
        req: ReleaseFileRequest,
    ) -> ToolResult<Ack> {
        self.call_ack(caller, ToolRequest::ReleaseFile { path: req.path })
            .await
    }

    /// `profile` is the agent definition, `task` its prompt, `name` a label (the engine
    /// names runs `<agent>-<n>`).
    async fn spawn_agent(
        &self,
        caller: &CallerIdentity,
        req: SpawnAgentRequest,
    ) -> ToolResult<SpawnAgentResponse> {
        let request = ToolRequest::SpawnAgent {
            agent: req.profile,
            prompt: req.task,
            repo: req.repo,
            key: req.key,
            label: req.name,
            worktree: req.worktree,
            items: req.items,
        };
        match self.call(caller, request).await? {
            ToolResponse::Spawned {
                agent,
                existing,
                worktree,
                branch,
                warning,
            } => Ok(SpawnAgentResponse {
                agent_id: agent.to_string(),
                existing,
                worktree,
                branch,
                warning,
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn create_worktree(
        &self,
        caller: &CallerIdentity,
        req: CreateWorktreeRequest,
    ) -> ToolResult<CreateWorktreeResponse> {
        let request = ToolRequest::CreateWorktree {
            name: req.name,
            repos: req.repos,
            base: req.base,
        };
        match self.call(caller, request).await? {
            ToolResponse::Worktree {
                name,
                branch,
                existing,
                repos,
            } => Ok(CreateWorktreeResponse {
                name,
                branch,
                existing,
                repos: repos
                    .into_iter()
                    .map(|(repo, dir)| (repo, dir.display().to_string()))
                    .collect(),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn integrate_worktree(
        &self,
        caller: &CallerIdentity,
        req: IntegrateWorktreeRequest,
    ) -> ToolResult<IntegrateWorktreeResponse> {
        let request = ToolRequest::IntegrateWorktree { name: req.name };
        match self.call(caller, request).await? {
            ToolResponse::Integrated {
                integrated,
                branch,
                repos,
            } => Ok(IntegrateWorktreeResponse {
                integrated,
                next: (!integrated).then(|| {
                    format!(
                        "In each repository in conflict, run `git merge {branch}`, resolve the \
                         conflicts, commit, then call `integrate_worktree` again."
                    )
                }),
                repos: repos
                    .into_iter()
                    .map(|(repo, merge)| {
                        let merged = match merge {
                            RepoMerge::Merged { commit } => MergedRepo {
                                outcome: "merged".into(),
                                commit: Some(commit),
                                conflicts: Vec::new(),
                            },
                            RepoMerge::UpToDate => MergedRepo {
                                outcome: "up_to_date".into(),
                                commit: None,
                                conflicts: Vec::new(),
                            },
                            RepoMerge::Conflict { files } => MergedRepo {
                                outcome: "conflict".into(),
                                commit: None,
                                conflicts: files,
                            },
                        };
                        (repo, merged)
                    })
                    .collect(),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn wait_agent(
        &self,
        caller: &CallerIdentity,
        req: WaitAgentRequest,
    ) -> ToolResult<WaitAgentResponse> {
        let request = ToolRequest::WaitAgent {
            agents: vec![AgentId::from(req.agent_id)],
        };
        match self.call(caller, request).await? {
            ToolResponse::Waited { results } => {
                let result = results
                    .into_iter()
                    .next()
                    .ok_or_else(|| McpToolError::NotFound("no such sub-agent".to_owned()))?;
                Ok(WaitAgentResponse {
                    status: if result.succeeded { "done" } else { "failed" }.to_owned(),
                    result: if result.succeeded {
                        result.message
                    } else {
                        result.error
                    },
                })
            }
            other => Err(unexpected(&other)),
        }
    }

    async fn read_result(
        &self,
        caller: &CallerIdentity,
        req: ReadResultRequest,
    ) -> ToolResult<ReadResultResponse> {
        let request = ToolRequest::ReadResult {
            agent: AgentId::from(req.agent_id),
        };
        match self.call(caller, request).await? {
            ToolResponse::AgentResult { status, result } => Ok(ReadResultResponse {
                status: status_name(status).to_owned(),
                result: result.and_then(|r| r.message.or(r.error)),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn stop_agent(
        &self,
        caller: &CallerIdentity,
        req: StopAgentRequest,
    ) -> ToolResult<StopAgentResponse> {
        let request = ToolRequest::StopAgent {
            agent: AgentId::from(req.agent_id),
        };
        match self.call(caller, request).await? {
            ToolResponse::Stopped { agents } => Ok(StopAgentResponse {
                stopped: agents.iter().map(ToString::to_string).collect(),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn complete_step(
        &self,
        caller: &CallerIdentity,
        req: CompleteStepRequest,
    ) -> ToolResult<Ack> {
        let summary = Some(req.summary).filter(|s| !s.trim().is_empty());
        self.call_ack(caller, ToolRequest::CompleteStep { summary })
            .await
    }

    async fn write_artifact(
        &self,
        caller: &CallerIdentity,
        req: WriteArtifactRequest,
    ) -> ToolResult<WriteArtifactResponse> {
        let request = ToolRequest::WriteArtifact {
            name: req.name,
            content: Some(req.content),
            path: None,
        };
        match self.call(caller, request).await? {
            ToolResponse::ArtifactWritten {
                document, warning, ..
            } => Ok(WriteArtifactResponse {
                ok: true,
                document: document.map(published),
                warning,
            }),
            other => Err(unexpected(&other)),
        }
    }

    /// `approve` → approved; `request_changes` and `reject` → changes requested,
    /// with the comments as the single point.
    async fn submit_verdict(
        &self,
        caller: &CallerIdentity,
        req: SubmitVerdictRequest,
    ) -> ToolResult<Ack> {
        let (verdict, prefix) = match req.verdict {
            VerdictKind::Approve => (Verdict::Approved, ""),
            VerdictKind::RequestChanges => (Verdict::ChangesRequested, ""),
            VerdictKind::Reject => (Verdict::ChangesRequested, "rejected: "),
        };
        let points = if req.comments.trim().is_empty() {
            Vec::new()
        } else {
            vec![format!("{prefix}{}", req.comments)]
        };
        let request = ToolRequest::SubmitVerdict {
            verdict,
            points,
            criteria: Vec::new(),
        };
        self.call_ack(caller, request).await
    }

    /// The proposal goes to the inbox through [`crate::EngineEvent::TaskProposed`];
    /// the task id is only known once the human accepts it, so the returned id is
    /// a placeholder (`proposed`).
    async fn propose_task(
        &self,
        caller: &CallerIdentity,
        req: ProposeTaskRequest,
    ) -> ToolResult<ProposeTaskResponse> {
        let request = ToolRequest::ProposeTask {
            title: req.title,
            description: req.description,
            success_criteria: Vec::new(),
        };
        self.call(caller, request).await?;
        Ok(ProposeTaskResponse {
            task_id: "proposed".to_owned(),
        })
    }

    async fn start_run(
        &self,
        caller: &CallerIdentity,
        req: StartRunRequest,
    ) -> ToolResult<StartRunResponse> {
        let request = ToolRequest::StartRun {
            key: req.key,
            prompt: req.prompt,
            title: req.title,
            orchestration: req.orchestration,
            project: req.project,
            repos: req.repos,
            inputs: req.inputs,
        };
        match self.call(caller, request).await? {
            ToolResponse::RunStarted {
                run,
                orchestration,
                branch,
                existing,
            } => Ok(StartRunResponse {
                run_id: run.to_string(),
                orchestration,
                branch,
                existing,
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn concierge_tool(
        &self,
        caller: &CallerIdentity,
        name: &str,
        args: serde_json::Value,
    ) -> ToolResult<serde_json::Value> {
        if caller.role != McpRole::Concierge {
            return Err(McpToolError::Forbidden(format!(
                "{name} is for the concierge"
            )));
        }
        let host = self
            .services()?
            .concierge_host()
            .ok_or_else(|| McpToolError::Failed("the concierge is not available".to_owned()))?;
        host.tool(&caller.execution, name, args)
            .await
            .map_err(|e| match e {
                crate::concierge::ConciergeToolError::Invalid(m) => McpToolError::Invalid(m),
                crate::concierge::ConciergeToolError::NotFound(m) => McpToolError::NotFound(m),
                crate::concierge::ConciergeToolError::Failed(m) => McpToolError::Failed(m),
            })
    }
}

/// Convenience: the backend the engine's own server uses.
pub(crate) fn engine_backend(services: &Arc<Services>) -> Arc<dyn ToolBackend> {
    Arc::new(McpBackend::weak(Arc::downgrade(services)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_round_trip_their_kind() {
        let cases = [
            (ToolErrorCode::NotFound, ToolErrorCode::NotFound),
            (ToolErrorCode::Forbidden, ToolErrorCode::Forbidden),
            (ToolErrorCode::InvalidInput, ToolErrorCode::InvalidInput),
            (ToolErrorCode::Refused, ToolErrorCode::Internal),
            (ToolErrorCode::Internal, ToolErrorCode::Internal),
        ];
        for (code, back) in cases {
            let mcp = to_mcp_error(ToolError::new(code, "boom"));
            assert!(mcp.to_string().contains("boom"));
            assert_eq!(from_mcp_error(&mcp).code, back);
        }
    }

    #[test]
    fn identity_and_roles() {
        let identity = CallerIdentity {
            project: "p".into(),
            execution: "e1".into(),
            task: None,
            step: Some("s".into()),
            agent: "dev-1".into(),
            role: McpRole::Agent,
        };
        let caller = caller_of(&identity);
        assert_eq!(caller.execution.as_str(), "e1");
        assert_eq!(caller.agent.as_str(), "dev-1");
        assert_eq!(mcp_role(Role::Supervisor), McpRole::Supervisor);
        assert_eq!(mcp_role(Role::SubAgent), McpRole::Agent);
    }

    #[test]
    fn permission_decisions_have_claude_shape() {
        let allow = McpDecision::Allow {
            updated_input: serde_json::json!({"command": "ls"}),
        };
        assert_eq!(
            serde_json::to_value(allow).unwrap_or_default(),
            serde_json::json!({"behavior": "allow", "updatedInput": {"command": "ls"}})
        );
        let deny = McpDecision::Deny {
            message: PERMISSION_DENIED_MESSAGE.into(),
            interrupt: None,
        };
        assert_eq!(
            serde_json::to_value(deny).unwrap_or_default(),
            serde_json::json!({"behavior": "deny", "message": PERMISSION_DENIED_MESSAGE})
        );
    }
}
