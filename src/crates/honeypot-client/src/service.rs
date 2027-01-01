//! The [`ServiceClient`] trait and the events it streams.

use super::*;
use honeypot_api::changes::Change;
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};
use std::sync::mpsc::Receiver;

#[derive(Debug, Clone, PartialEq)]
pub enum ServiceEvent {
    /// A new line in the journal of an execution.
    Log {
        execution: ExecutionId,
        entry: LogEntry,
    },
    /// Something changed, nobody says what: read everything again.
    Changed,
    /// A change that says what it touches.
    Touched(Change),
    /// What was asked for is here ([`cache::CachedClient`]). Nothing changed in the service.
    Ready,
    /// The live event stream is up (again): the connection banner can go.
    Connected,
    /// The live event stream dropped (translated reason); the client reconnects on its own.
    Disconnected(String),
}

/// The three list reads in a cache refresh can share the same open tasks.
/// The cache owns the batch, so it never crosses a write or a service event.
#[derive(Default)]
pub struct BoardReads {
    pub(crate) tasks: std::sync::OnceLock<ClientResult<OpenTasks>>,
}

pub(crate) struct OpenTasks {
    pub tasks: Vec<api::ApiTask>,
    pub activity: Option<std::collections::HashMap<ExecutionId, api::ApiExecution>>,
}

/// Everything the UI needs from the service. Methods may block on the network: the UI reads
/// through [`cache::CachedClient`] (never blocks) and the shell runs writes off the UI thread.
pub trait ServiceClient:
    config::ConfigClient
    + AccountsClient
    + AgentReviewClient
    + board::BoardClient
    + CodeClient
    + GroupsClient
    + GuideClient
    + LaunchPreviewClient
    + LifecycleClient
    + TaskAttachmentClient
    + PlacesClient
    + PhonesClient
    + PointsClient
    + ProjectSheetClient
    + ResultsClient
    + ReviewClient
    + RolesClient
    + ConversationClient
    + SignInClient
    + TeamClient
    + UpdateClient
    + TicketsClient
    + TriesClient
    + VisitClient
    + LogbookClient
    + Send
    + Sync
    + 'static
{
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>>;
    fn projects_in(&self, _: &BoardReads) -> ClientResult<Vec<ProjectSummary>> {
        self.projects()
    }
    fn counters_in(&self, _: &BoardReads) -> ClientResult<Counters> {
        self.counters()
    }
    fn kanban_in(&self, _: &BoardReads) -> ClientResult<Vec<TaskCard>> {
        self.kanban()
    }
    /// Projects of the root folder not added yet: they can be added from the app.
    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>>;
    /// Adds a project of the root folder to the active list (`POST /projects`).
    fn add_project(&self, project: &ProjectId) -> ClientResult<()>;
    /// Removes a project from the active list (`DELETE /projects/{id}`). Nothing is deleted on
    /// disk; the service refuses (`project_busy`) while an execution of the project is live.
    fn remove_project(&self, project: &ProjectId) -> ClientResult<()>;
    fn counters(&self) -> ClientResult<Counters>;

    /// All tasks of all projects, in priority order (the "To do" order matters).
    fn kanban(&self) -> ClientResult<Vec<TaskCard>>;
    /// Title, description, criteria and dependency of a task, to fill the edit form.
    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields>;
    /// Opens the launch of an execution for an existing task.
    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId>;
    /// Closed tasks of all projects, most recently closed first.
    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>>;
    /// Closes a finished task and frees its worktrees, checkpoints and merged branches; returns
    /// what was freed and what was kept. The service refuses while an execution is live.
    fn close_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>>;
    /// [`ServiceClient::close_task`], after stopping what still runs or waits in the task.
    fn end_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        self.close_task(project, task)
    }
    /// Puts a closed task back on the Board.
    fn reopen_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<()>;
    /// Puts a task aside for this many hours; it comes back sooner when the human acts on it.
    fn snooze_task(&self, task: &TaskId, hours: u32) -> ClientResult<()>;
    fn unsnooze_task(&self, task: &TaskId) -> ClientResult<()>;
    /// Keeps a task at hand, or no longer.
    fn pin_task(&self, task: &TaskId, on: bool) -> ClientResult<()>;

    /// Latest execution of a task, `None` if it never started.
    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>>;
    /// [`ServiceClient::execution`] without what takes long to work out: its `diff_stats` and its
    /// `lanes` are empty.
    fn execution_record(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        self.execution(task)
    }
    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()>;
    /// Message to one running agent (`dev-1`), without stopping it. Says whether the agent
    /// reads it now or at the end of its turn.
    fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery>;
    /// The agents of an execution that had a session, in start order.
    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>>;
    /// One agent's session as a chat.
    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript>;

    /// Read a suffix of the conversation. Older services may return all entries.
    fn recent_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
        _limit: usize,
    ) -> ClientResult<AgentTranscript> {
        self.transcript(execution, agent)
    }

    fn shared_recent_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
        limit: usize,
    ) -> ClientResult<std::sync::Arc<AgentTranscript>> {
        self.recent_transcript(execution, agent, limit)
            .map(std::sync::Arc::new)
    }

    /// A snapshot that multiple screens can keep without copying the conversation.
    fn shared_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
    ) -> ClientResult<std::sync::Arc<AgentTranscript>> {
        self.transcript(execution, agent).map(std::sync::Arc::new)
    }
    fn log(&self, execution: &ExecutionId) -> ClientResult<Vec<LogEntry>>;
    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData>;
    fn artifact(&self, execution: &ExecutionId, name: &str) -> ClientResult<String>;

    fn inbox(&self) -> ClientResult<Vec<Decision>>;
    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()>;
    /// Dismisses a stall alert (`POST /alerts/{id}/dismiss`). An alert already gone is not an
    /// error: the caller only refreshes.
    fn dismiss_alert(&self, alert: &RequestId) -> ClientResult<()> {
        let _ = alert;
        Err(ClientError::NotFound("alerts".into()))
    }
    fn review(&self, task: &TaskId) -> ClientResult<ReviewView>;

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>>;
    /// The orchestrations visible from a project (the root ones without one): what the
    /// orchestration editor lists.
    fn orchestrations_in(
        &self,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<OrchestrationSummary>> {
        let _ = project;
        self.orchestrations()
    }
    /// The agents visible from a project (all root agents without one).
    fn agents(&self, project: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>>;
    /// Reads the root folder again (`POST /catalog/reload`), after a YAML file was edited.
    fn reload_catalog(&self) -> ClientResult<()>;
    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings>;

    fn chats(&self, project: &ProjectId) -> ClientResult<Vec<ChatSummary>>;
    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail>;
    /// A new chat. Without agent and harness: the project's `chat` agent, or Claude Code when
    /// the project has none.
    fn create_chat(&self, project: &ProjectId, options: NewChat) -> ClientResult<ChatId>;
    /// Stops the chat session (the next message starts it again).
    fn stop_chat(&self, chat: &ChatId) -> ClientResult<()>;
    /// Stops a chat and deletes its conversation, for good.
    fn delete_chat(&self, chat: &ChatId) -> ClientResult<()>;
    /// The bytes of an image sent with a message (`attachments/<file>` of the conversation).
    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>>;
    /// Writes to a chat; starts or resumes its session.
    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery>;
    /// Answers a permission the chat agent asked for (chats have no inbox item).
    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()>;

    /// The machine settings (`GET /settings`).
    fn global_settings(&self) -> ClientResult<GlobalSettings> {
        Err(ClientError::NotFound("settings".into()))
    }
    /// Saves the machine settings; limits apply at once, a new root folder after a restart.
    fn save_global_settings(&self, settings: MachineSettings) -> ClientResult<GlobalSettings> {
        let _ = settings;
        Err(ClientError::NotFound("settings".into()))
    }
    /// Installed, version and logged-in state of each harness (no LLM call).
    fn harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        Err(ClientError::NotFound("harnesses".into()))
    }

    /// The concierge: its digest, agent and state (`GET /concierge`). `None`: this service has
    /// no concierge (an older version); the UI shows nothing about it.
    fn concierge(&self) -> ClientResult<Option<concierge::ConciergeView>> {
        Ok(None)
    }
    /// "Faire le point" (`POST /concierge/digest`). The digest arrives with a service event.
    fn request_digest(&self) -> ClientResult<()> {
        Err(ClientError::NotFound("concierge".into()))
    }
    /// Creates `agents/concierge.yaml` (`POST /concierge/agent`).
    fn create_concierge_agent(
        &self,
        draft: concierge::AgentDraft,
    ) -> ClientResult<concierge::ConciergeWrite> {
        let _ = draft;
        Err(ClientError::NotFound("concierge".into()))
    }
    /// Changes some fields of the agent file (`PUT /concierge/agent`).
    fn update_concierge_agent(
        &self,
        patch: concierge::AgentPatch,
    ) -> ClientResult<concierge::ConciergeWrite> {
        let _ = patch;
        Err(ClientError::NotFound("concierge".into()))
    }
    /// The concierge block of the machine settings.
    fn concierge_settings(&self) -> ClientResult<concierge::ConciergeSettings> {
        Err(ClientError::NotFound("settings".into()))
    }
    /// Saves the concierge block; the other settings are left as they are.
    fn save_concierge_settings(
        &self,
        settings: concierge::ConciergeSettings,
    ) -> ClientResult<concierge::ConciergeSettings> {
        let _ = settings;
        Err(ClientError::NotFound("settings".into()))
    }

    /// The person is back in front of the app: they may have touched the files, or Git, elsewhere.
    /// Only a client that keeps what it reads has something to do.
    fn look_at_files(&self) {}

    /// Event stream (WebSocket in the real client). Each call returns a new receiver.
    fn subscribe(&self) -> Receiver<ServiceEvent>;
}
