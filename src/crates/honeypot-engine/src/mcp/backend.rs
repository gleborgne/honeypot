//! The [`ToolBackend`] implementation: one method per MCP tool.

use async_trait::async_trait;
use honeypot_core::{ItemSpec, PermissionDecision, RunsOn};
use honeypot_mcp::{
    Ack, AddPointRequest, AgentInfo as McpAgentInfo, AgentMessage, AgentProfile, AskHumanRequest,
    AskHumanResponse, CallerIdentity, ClaimFileRequest, ClaimFileResponse, CompleteStepRequest,
    CreateWorktreeRequest, CreateWorktreeResponse, FailedAgent, IntegrateWorktreeRequest,
    IntegrateWorktreeResponse, ListAgentsRequest, ListAgentsResponse, MergedRepo,
    PermissionDecision as McpDecision, PermissionRequest, ProposeTaskRequest, ProposeTaskResponse,
    PublishDocumentRequest, PublishedDocument, ReadDocumentRequest, ReadMessagesRequest,
    ReadMessagesResponse, ReadNotesRequest, ReadNotesResponse, ReadResultRequest,
    ReadResultResponse, RefusedChange, ReleaseFileRequest, ReportProgressRequest, Role as McpRole,
    RunCheckRequest, RunCheckResponse, SendMessageRequest, SendMessageResponse, SpawnAgentRequest,
    SpawnAgentResponse, StartRunRequest, StartRunResponse, StopAgentRequest, StopAgentResponse,
    SubmitResultRequest, SubmitVerdictRequest, TaskCall, ToolBackend, ToolError as McpToolError,
    ToolResult, UpdateItemRequest, UpdateItemsRequest, UpdateItemsResponse, VerdictKind,
    WaitAgentRequest, WaitAgentResponse, WriteArtifactRequest, WriteArtifactResponse,
    WriteNoteRequest,
};
use serde_json::Value;

use crate::execution::team::NO_REPORT;
use crate::permissions::launches::started_agents;
use crate::tasks::ChatTaskCall;
use crate::tools::{AgentId, AgentMail, ItemChange, RepoMerge, ToolRequest, ToolResponse, Verdict};

use super::chat_tasks::chat_request;
use super::mapping::{
    answer_text, criterion_checked, note_for_human, note_scope, point_checked, progress_line,
    published, questions, role_name, status_name, task_request, tries, unexpected,
};
use super::{LAUNCH_DENIED_MESSAGE, McpBackend, PERMISSION_DENIED_MESSAGE, caller_of};

#[async_trait]
impl ToolBackend for McpBackend {
    fn mail_for(&self, caller: &CallerIdentity) -> Option<String> {
        self.tools().ok()?.to_attach(&caller_of(caller))
    }

    async fn ask_human(
        &self,
        caller: &CallerIdentity,
        req: AskHumanRequest,
    ) -> ToolResult<AskHumanResponse> {
        let mut question = req.question;
        if let Some(context) = req.context.filter(|c| !c.trim().is_empty()) {
            question.push_str(&format!("\n\nContext: {context}"));
        }
        let options = req.options;
        match self
            .call(caller, ToolRequest::AskHuman { question, options })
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
        if matches!(caller.role, McpRole::Concierge | McpRole::TaskConcierge) {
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
        let launches = !started_agents(&req.tool_name, &req.input).is_empty();
        let request = ToolRequest::RequestPermission {
            tool: req.tool_name.clone(),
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
                message: if launches {
                    LAUNCH_DENIED_MESSAGE.to_owned()
                } else {
                    let caller = caller_of(caller);
                    (self.services()?.execution(&caller.execution))
                        .and_then(|ctx| ctx.instead_of(&caller.agent, &req.tool_name, &req.input))
                        .unwrap_or_else(|| PERMISSION_DENIED_MESSAGE.to_owned())
                },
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
                    waits_for: i.waits_for,
                    files: i.files,
                })
                .collect(),
            based_on: req.based_on,
            questions: req.questions.map(questions),
            tries: req.tries.map(tries),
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

    async fn update_items(
        &self,
        caller: &CallerIdentity,
        req: UpdateItemsRequest,
    ) -> ToolResult<UpdateItemsResponse> {
        let items = req.items.into_iter().map(|i| ItemChange {
            id: i.id,
            status: i.status,
            note: i.note,
        });
        let request = ToolRequest::UpdateItems {
            items: items.collect(),
        };
        match self.call(caller, request).await? {
            ToolResponse::ItemsUpdated { updated, refused } => Ok(UpdateItemsResponse {
                updated,
                refused: refused
                    .into_iter()
                    .map(|r| RefusedChange {
                        id: r.id,
                        reason: r.reason,
                    })
                    .collect(),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn write_note(&self, caller: &CallerIdentity, req: WriteNoteRequest) -> ToolResult<Ack> {
        let request = ToolRequest::WriteNote {
            topic: req.topic,
            text: req.text,
            scope: note_scope(req.scope),
            for_human: note_for_human(req.audience, req.kind)?,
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
            steps: req.steps,
            result: req.result,
            name: req.name,
        };
        let mut ack = Ack::ok();
        if matches!(
            self.call(caller, request).await?,
            ToolResponse::ProgressIgnored
        ) {
            ack.ok = false;
            ack.note = Some(honeypot_i18n::tr("tool.progress.ignored"));
        }
        Ok(ack)
    }

    async fn send_message(
        &self,
        caller: &CallerIdentity,
        req: SendMessageRequest,
    ) -> ToolResult<SendMessageResponse> {
        let waits = req.wait_seconds.is_some_and(|s| s > 0);
        let request = ToolRequest::SendMessage {
            to: req.to,
            text: req.body,
            needs_reply: req.needs_reply,
            reply_to: req.reply_to,
            wait_seconds: req.wait_seconds,
            reply_within: req.reply_within,
        };
        match self.call(caller, request).await? {
            ToolResponse::MessageSent {
                id, answer, note, ..
            } => Ok(SendMessageResponse {
                ok: true,
                id,
                unanswered: waits && answer.is_none() && note.is_none(),
                note,
                answer: answer.map(agent_message),
            }),
            other => Err(unexpected(&other)),
        }
    }

    /// Messages are consumed when read, so `unread_only` is always honoured.
    async fn read_messages(
        &self,
        caller: &CallerIdentity,
        _req: ReadMessagesRequest,
    ) -> ToolResult<ReadMessagesResponse> {
        match self.call(caller, ToolRequest::ReadMessages).await? {
            ToolResponse::Messages { messages } => Ok(ReadMessagesResponse {
                messages: messages.into_iter().map(agent_message).collect(),
            }),
            other => Err(unexpected(&other)),
        }
    }

    async fn list_agents(
        &self,
        caller: &CallerIdentity,
        req: ListAgentsRequest,
    ) -> ToolResult<ListAgentsResponse> {
        let request = ToolRequest::ListAgents {
            models_of: req.models_of,
        };
        match self.call(caller, request).await? {
            ToolResponse::Agents {
                agents,
                available,
                harnesses,
                models,
            } => Ok(ListAgentsResponse {
                you: format!("{} of {}", caller.agent, caller.execution),
                task: caller.task.clone(),
                models,
                available_profiles: available
                    .into_iter()
                    .map(|p| AgentProfile {
                        name: p.name,
                        harness: p.harness,
                        model: p.model,
                    })
                    .collect(),
                available_harnesses: harnesses,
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
            optional: req.optional,
            early_result: req.early_result,
            worker: req.worker,
            runs_on: RunsOn {
                harness: req.harness,
                model: req.model,
                effort: req.effort,
            },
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
        let request = ToolRequest::IntegrateWorktree {
            name: req.name,
            ask_human: req.ask_human,
        };
        match self.call(caller, request).await? {
            ToolResponse::Integrated {
                integrated,
                branch: _,
                repos,
                advice,
            } => Ok(IntegrateWorktreeResponse {
                integrated,
                next: advice,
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
        let any = !req.any.is_empty();
        let agents: Vec<AgentId> = match req.agent_id.filter(|id| !id.trim().is_empty()) {
            Some(id) if !any => vec![AgentId::from(id)],
            None if any => req.any.into_iter().map(AgentId::from).collect(),
            _ => {
                return Err(McpToolError::Invalid(
                    "give either `agent_id` or `any`".to_owned(),
                ));
            }
        };
        let request = ToolRequest::WaitAgent { agents, any };
        match self.call(caller, request).await? {
            ToolResponse::Waited {
                results,
                failed,
                requests,
                remaining,
            } => {
                let failed_meanwhile: Vec<FailedAgent> = failed
                    .into_iter()
                    .map(|r| FailedAgent {
                        agent_id: r.agent.to_string(),
                        error: r.error,
                    })
                    .collect();
                let first = results.into_iter().next();
                let agent_id = (first.as_ref().filter(|_| any)).map(|r| r.agent.to_string());
                let (status, result) = match first {
                    Some(r) if r.succeeded => {
                        ("done", r.report().or_else(|| Some(NO_REPORT.to_owned())))
                    }
                    Some(r) => ("failed", r.error),
                    None if any && remaining.is_empty() => ("read", None),
                    None => ("running", None),
                };
                let remaining = remaining.iter().filter(|_| any);
                Ok(WaitAgentResponse {
                    status: status.to_owned(),
                    agent_id,
                    result,
                    remaining: remaining.map(ToString::to_string).collect(),
                    failed_meanwhile,
                    requests: requests.into_iter().map(agent_message).collect(),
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
                result: result.map(|r| r.whole().unwrap_or_else(|| NO_REPORT.to_owned())),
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

    async fn submit_result(
        &self,
        caller: &CallerIdentity,
        req: SubmitResultRequest,
    ) -> ToolResult<Ack> {
        let SubmitResultRequest { done, left, risks } = req;
        self.call_ack(caller, ToolRequest::SubmitResult { done, left, risks })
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
                document,
                note,
                warning,
                ..
            } => Ok(WriteArtifactResponse {
                ok: true,
                document: document.map(published),
                note,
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
            criteria: req.criteria.into_iter().map(criterion_checked).collect(),
            checked: req.points.into_iter().map(point_checked).collect(),
            remarks: req.remarks,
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

    async fn task_call(&self, caller: &CallerIdentity, call: TaskCall) -> ToolResult<Value> {
        if caller.role == McpRole::Chat {
            return self.chat_call(caller, chat_request(call)?).await;
        }
        match self.call(caller, task_request(call)).await? {
            ToolResponse::Facts { facts } => Ok(facts),
            other => Err(unexpected(&other)),
        }
    }

    async fn add_point(&self, caller: &CallerIdentity, req: AddPointRequest) -> ToolResult<Value> {
        let AddPointRequest { task, text } = req;
        self.chat_call(caller, ChatTaskCall::AddPoint { task, text })
            .await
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
        if !matches!(caller.role, McpRole::Concierge | McpRole::TaskConcierge) {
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

fn agent_message(m: AgentMail) -> AgentMessage {
    AgentMessage {
        id: m.mail.id,
        from: m.mail.from,
        body: m.mail.text,
        sent_at: m.sent_at.to_string(),
        needs_reply: m.mail.needs_reply,
        reply_to: m.mail.reply_to,
    }
}
