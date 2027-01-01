//! [`ServiceClient`] over the service's HTTP API.

use super::*;
use crate::api::{self, ApiProject};
use crate::ws::{self, Backoff};
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};

impl ServiceClient for HttpClient {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        self.projects_in(&BoardReads::default())
    }

    fn projects_in(&self, batch: &BoardReads) -> ClientResult<Vec<ProjectSummary>> {
        let projects: Vec<ApiProject> = self.get("/projects")?;
        let tasks = &self.open_tasks(batch)?.tasks;
        Ok(projects
            .into_iter()
            // Only added projects have tasks; the others are in the root folder only.
            .filter(|p| p.added)
            .map(|p| ProjectSummary {
                name: p.name.unwrap_or_default(),
                active_tasks: api::active_tasks(tasks, &p.id),
                folders: p.repos.iter().map(|r| r.path.clone()).collect(),
                repos: p.repos.into_iter().map(|r| r.name).collect(),
                id: p.id,
            })
            .collect())
    }

    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>> {
        let projects: Vec<ApiProject> = self.get("/projects")?;
        Ok(projects
            .into_iter()
            .filter(|p| !p.added)
            .map(|p| p.id)
            .collect())
    }

    fn add_project(&self, project: &ProjectId) -> ClientResult<()> {
        self.send(
            Method::POST,
            "/projects",
            Some(&json!({ "id": project.as_str() })),
        )?;
        Ok(())
    }

    fn remove_project(&self, project: &ProjectId) -> ClientResult<()> {
        self.send(
            Method::DELETE,
            &format!("/projects/{}", segment(project.as_str())),
            None,
        )?;
        Ok(())
    }

    fn counters(&self) -> ClientResult<Counters> {
        self.counters_in(&BoardReads::default())
    }

    fn counters_in(&self, batch: &BoardReads) -> ClientResult<Counters> {
        let tasks = &self.open_tasks(batch)?.tasks;
        // An older service has no `/harnesses`: the header shows no harness.
        let harnesses = self.get::<api::ApiHarnesses>("/harnesses").ok();
        Ok(api::counters(tasks, harnesses.as_ref()))
    }

    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        self.kanban_in(&BoardReads::default())
    }

    fn kanban_in(&self, batch: &BoardReads) -> ClientResult<Vec<TaskCard>> {
        let crate::service::OpenTasks { activity, tasks } = self.open_tasks(batch)?;
        let now = Timestamp::now();
        let mut definitions: HashMap<ProjectId, Arc<ByName>> = HashMap::new();
        let mut cards = Vec::with_capacity(tasks.len());
        for task in tasks {
            // A missing execution leaves the card without progress rather than failing the board.
            // Older services ignore the query parameter.
            let legacy = task
                .latest_execution
                .as_ref()
                .filter(|_| activity.is_none())
                .and_then(|id| self.api_execution(id).ok());
            let exec = task
                .latest_execution
                .as_ref()
                .and_then(|id| activity.as_ref()?.get(id))
                .or(legacy.as_ref());
            let defs = definitions
                .entry(task.project.clone())
                .or_insert_with(|| self.definitions(&task.project));
            let def = exec.and_then(|e| defs.get(&e.orchestration));
            cards.push(api::task_card(task, exec, def, tasks, now));
        }
        Ok(cards)
    }

    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields> {
        let detail = self.task_detail(task)?;
        Ok(TaskFields {
            project: detail.project,
            title: detail.title,
            description: detail.description,
            criteria: detail.success_criteria,
            // The form picks one dependency.
            depends_on: detail.depends_on.first().cloned(),
        })
    }

    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId> {
        self.start_in(task, &options, None)
    }

    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>> {
        let kanban = self.get::<api::ApiKanban>("/kanban?include_closed=true")?;
        Ok(kanban.closed.iter().map(api::closed_task).collect())
    }

    fn close_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        let report: api::ApiCloseReport = self.post(
            &format!("/tasks/{}/close", segment(task.as_str())),
            &json!({}),
        )?;
        Ok(report.resources)
    }

    fn end_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        let path = format!("/tasks/{}/close?stop=true", segment(task.as_str()));
        let report: api::ApiCloseReport = self.post(&path, &json!({}))?;
        Ok(report.resources)
    }

    fn reopen_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/tasks/{}/reopen", segment(task.as_str())),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn snooze_task(&self, task: &TaskId, hours: u32) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/tasks/{}/snooze", segment(task.as_str())),
            Some(&json!({ "hours": hours })),
        )?;
        Ok(())
    }

    fn unsnooze_task(&self, task: &TaskId) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/tasks/{}/unsnooze", segment(task.as_str())),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn pin_task(&self, task: &TaskId, on: bool) -> ClientResult<()> {
        let verb = if on { "pin" } else { "unpin" };
        self.send(
            Method::POST,
            &format!("/tasks/{}/{verb}", segment(task.as_str())),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        let detail = self.task_detail(task)?;
        let Some(id) = detail.latest_execution else {
            return Ok(None);
        };
        self.view_of(&detail.project, &id).map(Some)
    }

    fn execution_record(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        let detail = self.task_detail(task)?;
        let Some(id) = detail.latest_execution else {
            return Ok(None);
        };
        self.recorded_view(&detail.project, &id)
            .map(|(_, view)| Some(view))
    }

    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()> {
        let base = format!("/executions/{}", segment(execution.as_str()));
        let path = match action {
            ControlAction::Pause => format!("{base}/pause"),
            ControlAction::Resume => format!("{base}/resume"),
            // The service cancels the innermost running step.
            ControlAction::CancelStep => format!("{base}/steps/cancel"),
        };
        self.send(Method::POST, &path, None)?;
        self.forget(execution);
        Ok(())
    }

    fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        let sent: api::ApiSent = self.post(
            &format!(
                "/executions/{}/sessions/{}/messages",
                segment(execution.as_str()),
                segment(agent)
            ),
            &api::message_body(&message),
        )?;
        Ok(sent.delivery)
    }

    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        let sessions: Vec<api::ApiSession> = self.get(&format!(
            "/executions/{}/sessions",
            segment(execution.as_str())
        ))?;
        Ok(sessions.into_iter().map(api::agent_session).collect())
    }

    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript> {
        let transcript: api::ApiTranscript = self.get(&format!(
            "/executions/{}/sessions/{}/transcript",
            segment(execution.as_str()),
            segment(agent)
        ))?;
        Ok(api::agent_transcript(transcript))
    }

    fn recent_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
        limit: usize,
    ) -> ClientResult<AgentTranscript> {
        self.shared_recent_transcript(execution, agent, limit)
            .map(Arc::unwrap_or_clone)
    }

    fn shared_recent_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
        limit: usize,
    ) -> ClientResult<Arc<AgentTranscript>> {
        self.transcript_page(execution, agent, limit)
    }

    fn log(&self, execution: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        let slot = self.journal_slot(execution);
        self.read_journal(execution, &slot)?;
        Ok(lock(&slot).entries.clone())
    }

    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData> {
        let text = self.send(
            Method::GET,
            &format!("/executions/{}/diff", segment(execution.as_str())),
            None,
        )?;
        Ok(api::parse_diff(&text))
    }

    fn artifact(&self, execution: &ExecutionId, name: &str) -> ClientResult<String> {
        let name: Vec<String> = name.split('/').map(segment).collect();
        self.send(
            Method::GET,
            &format!(
                "/executions/{}/artifacts/{}",
                segment(execution.as_str()),
                name.join("/")
            ),
            None,
        )
    }

    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        let inbox: api::ApiInbox = self.get("/inbox")?;
        let now = Timestamp::now();
        let mut decisions: Vec<Decision> = inbox
            .items
            .iter()
            .map(|item| api::decision(item, now))
            .collect();
        decisions.extend(
            inbox
                .proposals
                .iter()
                .map(|item| api::proposal_decision(item, now)),
        );
        // Stuck tasks are urgent: they come first (the screen groups them anyway).
        let alerts = inbox
            .alerts
            .iter()
            .filter_map(|item| api::alert_decision(item, now));
        decisions.splice(0..0, alerts);
        Ok(decisions)
    }

    fn dismiss_alert(&self, alert: &RequestId) -> ClientResult<()> {
        match self.send(
            Method::POST,
            &format!("/alerts/{}/dismiss", segment(alert.as_str())),
            Some(&json!({})),
        ) {
            // Already gone (the cause went away, or dismissed elsewhere): nothing to do.
            Ok(_) | Err(ClientError::NotFound(_)) => Ok(()),
            Err(ClientError::Api { code, .. }) if code == "unknown_alert" => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()> {
        if let Some((path, body)) = api::proposal_call(request, &answer.answer) {
            self.send(Method::POST, &path, Some(&body))?;
            return Ok(());
        }
        let Some(body) = api::answer_body(&answer) else {
            // "Pause the task": the request stays waiting, the execution pauses.
            return self.pause_for(request);
        };
        self.send(
            Method::POST,
            &format!("/inbox/{}/answer", segment(request.as_str())),
            Some(&body),
        )?;
        Ok(())
    }

    fn review(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let review = self.review_apart_from_its_code(task)?;
        // Without it the service refuses the answer when somebody changed the code.
        let mut code = self.review_code(&review.execution).unwrap_or_default();
        let diff = self.diff(&review.execution).unwrap_or_else(|_| {
            // Nothing is shown: an answer cannot say that these changes were.
            code.revision = None;
            DiffData::default()
        });
        Ok(ReviewView {
            code,
            diff,
            ..review
        })
    }

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        self.orchestrations_in(None)
    }

    fn orchestrations_in(
        &self,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<OrchestrationSummary>> {
        let entries = self.catalog("orchestrations", project)?;
        let diagnostics: api::ApiDiagnostics =
            self.get("/catalog/diagnostics")
                .unwrap_or(api::ApiDiagnostics {
                    diagnostics: Vec::new(),
                });
        Ok(entries
            .iter()
            .map(|entry| {
                let valid = !diagnostics.diagnostics.iter().any(|d| {
                    d.severity == "error"
                        && d.path
                            .as_deref()
                            .is_some_and(|p| api::same_path(p, &entry.path))
                });
                // The service runs on this machine: show the file as written when readable.
                let yaml = std::fs::read_to_string(&entry.path).ok();
                api::orchestration_summary(entry, yaml, valid)
            })
            .collect())
    }

    fn agents(&self, project: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>> {
        let entries = self.catalog("agents", project)?;
        let lang = honeypot_i18n::current_locale();
        let diagnostics: api::ApiDiagnostics = self
            .get(&format!("/catalog/diagnostics?lang={lang}"))
            .unwrap_or(api::ApiDiagnostics {
                diagnostics: Vec::new(),
            });
        Ok(entries
            .iter()
            .map(|entry| api::agent_detail(entry, &diagnostics.diagnostics))
            .collect())
    }

    fn reload_catalog(&self) -> ClientResult<()> {
        self.post::<Value>("/catalog/reload", &json!({})).map(drop)
    }

    fn global_settings(&self) -> ClientResult<GlobalSettings> {
        self.get_global_settings()
    }

    fn save_global_settings(&self, settings: MachineSettings) -> ClientResult<GlobalSettings> {
        self.put_global_settings(&settings)
    }

    fn harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        self.get_harness_health()
    }

    fn concierge(&self) -> ClientResult<Option<concierge::ConciergeView>> {
        self.get_concierge()
    }

    fn request_digest(&self) -> ClientResult<()> {
        self.post_digest()
    }

    fn create_concierge_agent(
        &self,
        draft: concierge::AgentDraft,
    ) -> ClientResult<concierge::ConciergeWrite> {
        self.post_concierge_agent(&draft)
    }

    fn update_concierge_agent(
        &self,
        patch: concierge::AgentPatch,
    ) -> ClientResult<concierge::ConciergeWrite> {
        self.put_concierge_agent(&patch)
    }

    fn concierge_settings(&self) -> ClientResult<concierge::ConciergeSettings> {
        self.get_concierge_settings()
    }

    fn save_concierge_settings(
        &self,
        settings: concierge::ConciergeSettings,
    ) -> ClientResult<concierge::ConciergeSettings> {
        self.put_concierge_settings(&settings)
    }

    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings> {
        let projects: Vec<ApiProject> = self.get("/projects")?;
        let found = projects
            .iter()
            .find(|p| &p.id == project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let agents = self.catalog("agents", Some(project))?;
        Ok(api::project_settings(found, &agents))
    }

    fn chats(&self, project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        let chats: Vec<api::ApiChat> =
            self.get(&format!("/projects/{}/chats", segment(project.as_str())))?;
        let now = Timestamp::now();
        Ok(chats.iter().map(|c| api::chat_summary(c, now)).collect())
    }

    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail> {
        let detail: api::ApiChatDetail = self.get(&format!("/chats/{}", segment(chat.as_str())))?;
        Ok(api::chat_detail(detail, Timestamp::now()))
    }

    fn create_chat(&self, project: &ProjectId, options: NewChat) -> ClientResult<ChatId> {
        let path = format!("/projects/{}/chats", segment(project.as_str()));
        let mut body = api::new_chat_body(&options);
        // The agent (default: `chat`) chooses the harness; without one, Claude Code (§9).
        let chat: api::ApiChat = match self.post(&path, &body) {
            Err(ClientError::Api { code, .. }) if code == "harness_required" => {
                body["harness"] = json!("claude");
                self.post(&path, &body)?
            }
            other => other?,
        };
        Ok(chat.id)
    }

    fn stop_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/chats/{}/stop", segment(chat.as_str())),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn delete_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.send(
            Method::DELETE,
            &format!("/chats/{}", segment(chat.as_str())),
            None,
        )?;
        Ok(())
    }

    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>> {
        self.check_door()?;
        let path = attachment_path(source, file);
        let bytes = self.runtime.block_on(async {
            let response = self
                .request(Method::GET, &path)
                .bearer_auth(self.token())
                .send()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))?;
            let status = response.status();
            if !status.is_success() {
                let text = response.text().await.unwrap_or_default();
                return Err(api::error_from(status.as_u16(), &text));
            }
            response
                .bytes()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))
        })?;
        Ok(bytes.to_vec())
    }

    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery> {
        let sent: api::ApiSent = self.post(
            &format!("/chats/{}/messages", segment(chat.as_str())),
            &api::message_body(&message),
        )?;
        Ok(sent.delivery)
    }

    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()> {
        let decision = if allow { "allow_once" } else { "deny" };
        self.send(
            Method::POST,
            &format!(
                "/chats/{}/requests/{}/answer",
                segment(chat.as_str()),
                segment(request.as_str())
            ),
            Some(&json!({ "decision": decision })),
        )?;
        Ok(())
    }

    fn subscribe(&self) -> Receiver<ServiceEvent> {
        let (tx, rx) = channel();
        let fixed = self.fixed_token.clone();
        let file = self.token_file.clone();
        let token = move || fixed.clone().unwrap_or_else(|| read_token(file.as_ref()));
        self.runtime.spawn(ws::follow_peer(
            self.base_url.clone(),
            token,
            tx,
            Backoff::default(),
            ws::Heartbeat::default(),
            self.peer.clone(),
            {
                let definitions = Arc::clone(&self.definitions);
                move |event: &ServiceEvent| definitions.hear(event)
            },
        ));
        rx
    }
}
