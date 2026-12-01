//! The seam between the UI and the HoneyPot service.
//!
//! The UI never holds business logic: it asks a [`ServiceClient`] for data and sends the user's
//! decisions back. Implementations:
//!
//! - [`mock::MockClient`]: realistic in-memory data taken from the design mockups (`--mock`).
//! - [`http::HttpClient`]: the real local service (REST + WebSocket); its calls block.
//! - [`cache::CachedClient`]: wraps the HTTP client so the UI thread never waits on the network:
//!   reads come from a snapshot refreshed in the background, by calls and by service events.
//!
//! The DTOs below are what the screens need; `api.rs` maps the service's JSON onto them.

pub mod api;
pub mod cache;
pub mod http;
pub mod mock;
pub mod ws;

#[cfg(test)]
mod service_test;

use std::fmt;
use std::sync::mpsc::Receiver;

use honeypot_core::{
    ChatId, ExecutionId, ExecutionStatus, ProjectId, RequestId, StepId, StepState, TaskId,
};

/// Why a client call failed. [`fmt::Display`] gives the translated text of the error banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The service has no endpoint for this yet (the screen degrades). Holds the name of a
    /// `ui.feature.*` key.
    NotSupported(&'static str),
    /// The service cannot be reached.
    Unavailable(String),
    /// The service refused the token.
    Unauthorized,
    /// The service answered with an error: its stable `code` and English `message`.
    Api {
        code: String,
        message: String,
    },
    /// The answer could not be read.
    BadResponse(String),
    NotFound(String),
    /// Not in the cache yet: a background fetch is on its way (nothing to show to the user).
    Loading,
    /// A date and time typed by the user could not be read (the text as typed).
    BadDate(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tr = honeypot_i18n::translate;
        let text = match self {
            Self::NotSupported(feature) => {
                // `feature` names a key of `ui.feature.*` (pause, reorder, chat...).
                let what = tr(&format!("ui.feature.{feature}"), &[]);
                tr("ui.error.not_supported", &[("what", what)])
            }
            Self::Unavailable(why) => tr("ui.error.unavailable", &[("detail", why.clone())]),
            Self::Unauthorized => tr("ui.error.unauthorized", &[]),
            Self::Api { code, message } => {
                // The service's codes are translated in the `api.error.*` catalogue.
                let key = format!("api.error.{code}");
                let known = tr(&key, &[]);
                let detail = if known != key {
                    known
                } else if message.is_empty() {
                    code.clone()
                } else {
                    message.clone()
                };
                tr("ui.error.api", &[("detail", detail)])
            }
            Self::BadResponse(why) => tr("ui.error.bad_response", &[("detail", why.clone())]),
            Self::NotFound(what) => tr("ui.error.not_found", &[("what", what.clone())]),
            Self::Loading => tr("ui.error.loading", &[]),
            Self::BadDate(text) => tr("ui.error.bad_date", &[("value", text.clone())]),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for ClientError {}

pub type ClientResult<T> = Result<T, ClientError>;

// ---------------------------------------------------------------- projects and counters

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub repos: Vec<String>,
    pub active_tasks: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HarnessUsage {
    pub name: String,
    pub used: u32,
    pub total: u32,
}

/// Live numbers of the header.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Counters {
    /// Executions that work on their own.
    pub running: usize,
    /// Executions waiting for a harness slot.
    pub queued: usize,
    pub harnesses: Vec<HarnessUsage>,
}

// ---------------------------------------------------------------- tasks and kanban

/// A small tag on a kanban card. The wording (FR/EN) is chosen by the view model.
#[derive(Debug, Clone, PartialEq)]
pub enum Badge {
    BlockedBy(usize),
    /// Free text: a date or a time chosen by the user.
    Scheduled(String),
    Agents(u32),
    Minutes(u32),
    InReviewStep,
    PermissionAsked,
    PlanToValidate,
    Question,
    StepFailed,
    Files(u32),
    PullRequest {
        number: u32,
        merged: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskCard {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
    pub orchestration: String,
    /// Status of the latest execution; `None` = never started (column `Todo`).
    pub status: Option<ExecutionStatus>,
    pub steps_total: usize,
    pub steps_done: usize,
    /// Index of the next step that waits for the human, if any.
    pub human_step: Option<usize>,
    /// Name of the step currently running (cockpit task list meta).
    pub current_step: Option<String>,
    pub minutes: Option<u32>,
    pub badges: Vec<Badge>,
    pub ticket: Option<String>,
    pub depends_on: Vec<TaskId>,
    /// Name of the task it waits for (display only).
    pub depends_on_title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkMode {
    #[default]
    Worktree,
    CurrentBranch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchWhen {
    Now,
    /// Free text date and time (`2026-12-02 09:00`).
    At(String),
    /// Create only; the task stays in "To do".
    Todo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewTaskRequest {
    pub project: ProjectId,
    pub title: String,
    pub ticket: Option<String>,
    pub description: String,
    pub criteria: Vec<String>,
    pub attachments: Vec<String>,
    pub depends_on: Option<TaskId>,
    pub launch: LaunchWhen,
    pub options: LaunchOptions,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LaunchOptions {
    pub orchestration: String,
    pub mode: WorkMode,
    pub repos: Vec<String>,
}

// ---------------------------------------------------------------- executions

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Agent,
    Supervised,
    HumanGate,
    Action,
    Loop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepView {
    pub id: StepId,
    pub kind: StepKind,
    pub state: StepState,
    /// Technical detail, shown under the step name (agent names, durations...).
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Read,
    Write,
    Command,
    Mcp,
    Idle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LaneStatus {
    WaitingFor(String),
    Writing,
    RunningTests,
    Finished,
    #[allow(dead_code)] // sent by the service for agents that only read
    Reading,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaneView {
    pub name: String,
    pub harness: String,
    /// Colored blocks with a relative width.
    pub blocks: Vec<(BlockKind, u8)>,
    pub status: LaneStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CheckpointLabel {
    AfterStep(StepId),
    /// Taken before the step started (what the service records): going back runs it again.
    BeforeStep(StepId),
    AgentFinished(String),
    TestsGreen,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    pub id: String,
    pub label: CheckpointLabel,
    pub minutes_ago: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Producer {
    You,
    Agent(String),
    Engine,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactRef {
    pub name: String,
    pub produced_by: Producer,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NextDecision {
    pub step: StepId,
    pub in_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiffStats {
    pub files: u32,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionView {
    pub id: ExecutionId,
    pub task: TaskId,
    pub orchestration: String,
    pub status: ExecutionStatus,
    pub mode: WorkMode,
    pub branch: Option<String>,
    pub repos: Vec<String>,
    pub minutes: u32,
    pub steps: Vec<StepView>,
    /// Index of the current step in `steps`.
    pub current_step: usize,
    pub lanes: Vec<LaneView>,
    pub checkpoints: Vec<Checkpoint>,
    pub artifacts: Vec<ArtifactRef>,
    pub next_decision: Option<NextDecision>,
    pub diff_stats: DiffStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Read,
    Write,
    Command,
    Mcp,
    You,
    /// A complete message of an agent.
    Message,
    /// A step or status change reported by the engine.
    Event,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LogEntry {
    /// `HH:MM`.
    pub time: String,
    pub kind: LogKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
    Hunk,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiffData {
    pub files: Vec<DiffFile>,
}

/// An action on a running execution (cockpit header and checkpoints).
#[derive(Debug, Clone, PartialEq)]
pub enum ControlAction {
    Pause,
    Resume,
    /// Cancels the step running now: it fails and follows its `on_error`.
    CancelStep,
    /// Goes back before a step (the id of a [`Checkpoint`]): its code is restored, it runs again.
    GoBackTo(String),
}

// ---------------------------------------------------------------- decisions

#[derive(Debug, Clone, PartialEq)]
pub enum DecisionBody {
    Permission {
        agent: String,
        command: String,
        reason: String,
    },
    Question {
        text: String,
        options: Vec<String>,
    },
    PlanReview {
        plan_file: String,
        author: String,
        title: String,
        steps: Vec<String>,
        criteria: Vec<String>,
    },
    DiffReview {
        summary: String,
        files: u32,
    },
    StepFailure {
        agent: Option<String>,
        error: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub id: RequestId,
    pub execution: ExecutionId,
    pub task: TaskId,
    pub task_title: String,
    pub project: ProjectId,
    pub step: StepId,
    pub minutes_ago: u32,
    pub body: DecisionBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionScope {
    Once,
    Project,
    Agent,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Allow(PermissionScope),
    Deny,
    Reply(String),
    PauseTask,
    Approve,
    RequestChanges,
    /// Reject and go back to the checkpoint.
    Reject,
    Retry,
    Skip,
    Abort,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnswerRequest {
    pub answer: Answer,
    pub comment: Option<String>,
}

// ---------------------------------------------------------------- review

#[derive(Debug, Clone, PartialEq)]
pub enum Proof {
    VerifiedBy(String),
    AutoTest(String),
    ToVerify,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CriterionView {
    pub text: String,
    pub proof: Proof,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewView {
    pub task: TaskId,
    pub execution: ExecutionId,
    pub project: ProjectId,
    pub title: String,
    pub step: StepId,
    pub step_index: usize,
    pub steps_total: usize,
    pub summary_author: String,
    /// Raw `summary.md`.
    pub summary_md: String,
    pub blocking_points: u32,
    pub tests_passed: u32,
    pub criteria: Vec<CriterionView>,
    pub diff: DiffData,
}

// ---------------------------------------------------------------- orchestrations, settings, chats

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    Project,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrchStep {
    pub id: String,
    pub kind: StepKind,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrchestrationSummary {
    pub id: String,
    pub scope: Scope,
    pub file: String,
    pub description: String,
    pub steps: Vec<OrchStep>,
    pub yaml: String,
    pub valid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionProfile {
    ReadOnly,
    ReadPlusTools,
    WriteWorktree,
    WriteHome,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentSetting {
    pub name: String,
    pub harness: String,
    pub model: String,
    pub permissions: PermissionProfile,
    pub scope: Scope,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepoSetting {
    pub name: String,
    pub path: String,
    pub setup: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HarnessSetting {
    pub name: String,
    pub how: String,
    pub used: u32,
    pub total: u32,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSettings {
    pub id: ProjectId,
    pub home: String,
    pub repos: Vec<RepoSetting>,
    pub agents: Vec<AgentSetting>,
    pub rules: String,
    pub harnesses: Vec<HarnessSetting>,
    pub notify_waiting: bool,
    pub notify_finished: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatSummary {
    pub id: ChatId,
    pub title: String,
    /// `claude · sonnet`.
    pub agent: String,
    pub minutes_ago: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolUse {
    Read(String),
    Command(String),
    Web(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChatMessage {
    User(String),
    Agent {
        text: Vec<String>,
        tools: Vec<ToolUse>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChange {
    Created,
    Modified,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatDetail {
    pub summary: ChatSummary,
    pub messages: Vec<ChatMessage>,
    /// File the agent is writing right now.
    pub writing: Option<String>,
    pub home: String,
    pub changed: Vec<(String, FileChange)>,
}

// ---------------------------------------------------------------- events

#[derive(Debug, Clone, PartialEq)]
pub enum ServiceEvent {
    /// A new line in the journal of an execution.
    Log {
        execution: ExecutionId,
        entry: LogEntry,
    },
    /// Something changed (task, execution, inbox): refresh.
    Changed,
    /// The live event stream is up (again): the connection banner can go.
    Connected,
    /// The live event stream dropped (translated reason); the client reconnects on its own.
    Disconnected(String),
}

// ---------------------------------------------------------------- the trait

/// Everything the UI needs from the service. Methods may block on the network: the UI reads
/// through [`cache::CachedClient`] (never blocks) and the shell runs writes off the UI thread.
pub trait ServiceClient: Send + Sync + 'static {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>>;
    /// Projects of the root folder not added yet: they can be added from the app.
    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>>;
    /// Adds a project of the root folder to the active list (`POST /projects`).
    fn add_project(&self, project: &ProjectId) -> ClientResult<()>;
    fn counters(&self) -> ClientResult<Counters>;

    /// All tasks of all projects, in priority order (the "To do" order matters).
    fn kanban(&self) -> ClientResult<Vec<TaskCard>>;
    fn create_task(&self, request: NewTaskRequest) -> ClientResult<TaskId>;
    /// Opens the launch of an execution for an existing task.
    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId>;
    /// Sorts the priorities of the "To do" column.
    fn reorder_todo(&self, project: &ProjectId, order: Vec<TaskId>) -> ClientResult<()>;

    /// Latest execution of a task, `None` if it never started.
    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>>;
    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()>;
    /// Message to one agent, without stopping it.
    fn send_message(&self, execution: &ExecutionId, agent: &str, text: &str) -> ClientResult<()>;
    fn log(&self, execution: &ExecutionId) -> ClientResult<Vec<LogEntry>>;
    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData>;
    fn artifact(&self, execution: &ExecutionId, name: &str) -> ClientResult<String>;
    fn scratchpad(&self, execution: &ExecutionId) -> ClientResult<String>;

    fn inbox(&self) -> ClientResult<Vec<Decision>>;
    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()>;
    fn review(&self, task: &TaskId) -> ClientResult<ReviewView>;

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>>;
    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings>;

    fn chats(&self, project: &ProjectId) -> ClientResult<Vec<ChatSummary>>;
    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail>;
    fn create_chat(&self, project: &ProjectId, agent: &str) -> ClientResult<ChatId>;
    fn send_chat(&self, chat: &ChatId, agent: &str, text: &str) -> ClientResult<()>;

    /// Event stream (WebSocket in the real client). Each call returns a new receiver.
    fn subscribe(&self) -> Receiver<ServiceEvent>;
}
