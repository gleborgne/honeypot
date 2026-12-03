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
pub mod concierge;
pub mod config;
pub mod http;
pub mod lifecycle;
pub mod mock;
pub mod settings;
pub mod task_attachments;
pub mod workstreams;
pub mod ws;

#[cfg(test)]
mod service_test;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc::Receiver;

pub use settings::{
    GlobalSettings, HarnessHealth, MachineSettings, NotificationSettings, RootSource,
};

use honeypot_core::{
    ChatId, ExecutionId, ExecutionStatus, ProjectId, RequestId, StepId, StepState, TaskId,
};
use jiff::Timestamp;

/// Why a client call failed. [`fmt::Display`] gives the translated text of the error banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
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
            Self::Unavailable(why) => tr("ui.error.unavailable", &[("detail", why.clone())]),
            Self::Unauthorized => tr("ui.error.unauthorized", &[]),
            Self::Api { code, .. } => {
                // The service's codes are translated in the `api.error.*` catalogue.
                let key = format!("api.error.{code}");
                let known = tr(&key, &[]);
                if known == key {
                    // A code this app does not know (a newer service): a translated sentence
                    // with the code; the English message is for the logs.
                    tr("ui.error.api_unknown", &[("code", code.clone())])
                } else {
                    tr("ui.error.api", &[("detail", known)])
                }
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
    /// Human name (`name` of `project.yaml`); empty when unknown (the id stands for it).
    pub name: String,
    pub repos: Vec<String>,
    pub active_tasks: usize,
}

impl ProjectSummary {
    /// What the screens show: the human name, else the id.
    pub fn label(&self) -> String {
        project_label(&self.id, &self.name)
    }
}

/// The human name of a project, or its id while the name is unknown.
pub fn project_label(id: &ProjectId, name: &str) -> String {
    if name.trim().is_empty() {
        id.to_string()
    } else {
        name.to_owned()
    }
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
    /// The planned launch instant; the view model words it ("tomorrow 9:00").
    Scheduled(jiff::Timestamp),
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
    /// Human name of the project; empty when unknown (the id stands for it).
    pub project_name: String,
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
    /// Times and reasons of the latest execution (Home dashboard).
    pub activity: TaskActivity,
    /// The parent task, when this task is a workstream.
    pub parent: Option<ParentRef>,
    /// The workstreams of this task, when it is a parent.
    pub workstreams: Option<TaskWorkstreams>,
}

/// What the Home dashboard tells about a task's latest execution, besides its status.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskActivity {
    /// The latest execution, when the task has run (resume it from a list).
    pub execution: Option<ExecutionId>,
    /// 1-based position of the current step in the orchestration.
    pub step_number: Option<usize>,
    /// When the current step started.
    pub step_started_at: Option<Timestamp>,
    /// Time of the execution's latest journal event (the agents' last sign of life).
    pub last_event_at: Option<Timestamp>,
    /// When the execution started.
    pub started_at: Option<Timestamp>,
    /// Why the execution failed, stopped or paused (the service's text, user content).
    pub reason: Option<String>,
    /// The harness or quota the execution waits for, when it waits for a slot.
    pub waiting_slot: Option<String>,
}

impl TaskCard {
    /// The project as the screens show it: its human name, else its id.
    pub fn project_label(&self) -> String {
        project_label(&self.project, &self.project_name)
    }

    /// The parent task, when this task is a workstream whose parent still exists: it folds into
    /// the parent (no Home line of its own).
    pub fn live_parent(&self) -> Option<&ParentRef> {
        self.parent.as_ref().filter(|p| p.found)
    }

    /// The workstreams of this task (empty when it has none).
    pub fn workstream_list(&self) -> &[Workstream] {
        self.workstreams
            .as_ref()
            .map_or(&[], |w| w.items.as_slice())
    }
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

/// What the edit form shows of an existing task.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskFields {
    pub project: ProjectId,
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
    pub depends_on: Option<TaskId>,
}

/// What the edit form saves (`PATCH` of the task, then its dependency).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskEdit {
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
    pub depends_on: Option<TaskId>,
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
    /// When its current run started; `None` while it never ran.
    pub started_at: Option<Timestamp>,
    /// When it ended; `None` while it runs, waits or never ran.
    pub ended_at: Option<Timestamp>,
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
    /// When the agent last did something (message, tool call, output); `None` when unknown.
    pub last_activity: Option<Timestamp>,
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
    /// Why it failed, was interrupted or paused (the service's text).
    pub reason: Option<String>,
    /// The directories the agents work in (worktrees or repositories), for "Open in my IDE".
    pub workdirs: Vec<String>,
    /// Minutes since it entered its status (`None` when unknown).
    pub status_minutes: Option<u32>,
    /// Who works on each step (step id), with which harness and model.
    pub step_agents: BTreeMap<String, Vec<StepAgent>>,
    /// Its agents waiting for a slot, and why.
    pub queue: Vec<QueuedStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogKind {
    Read,
    Write,
    Command,
    Mcp,
    You,
    /// A complete message of an agent.
    Message,
    /// A step or status change reported by the engine.
    #[default]
    Event,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LogEntry {
    /// `HH:MM`.
    pub time: String,
    pub kind: LogKind,
    pub text: String,
    /// The step the line belongs to, when the event names one.
    pub step: Option<String>,
    /// The agent that acted, when the event names one.
    pub agent: Option<String>,
    /// What the line means, for the activity summary.
    pub fact: LogFact,
}

impl LogEntry {
    /// A failed tool call or an agent error.
    pub fn is_error(&self) -> bool {
        matches!(self.fact, LogFact::Error | LogFact::StepFailed)
            || matches!(self.fact, LogFact::Tests { failed, .. } if failed > 0)
    }
}

/// What a log line means, beyond its text: the facts the activity summary counts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LogFact {
    #[default]
    None,
    /// A file written or edited (its path).
    Wrote(String),
    /// A shell command (its text).
    Ran(String),
    /// A test run's counts, read from a command's output.
    Tests {
        passed: u32,
        failed: u32,
    },
    /// The agent asked a permission.
    Permission,
    /// The step asked the human a question.
    Question,
    /// The step asked for a review (relecture).
    Review,
    /// A failed tool call or an agent error.
    Error,
    /// An artifact written (its name).
    Artifact(String),
    /// A checkpoint created.
    Checkpoint,
    /// The human answered a decision.
    Answered,
    /// The human sent a message to an agent.
    Instruction,
    /// A complete agent message.
    Message,
    StepSucceeded,
    StepFailed,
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
}

// ---------------------------------------------------------------- decisions

#[derive(Debug, Clone, PartialEq)]
pub enum DecisionBody {
    Permission {
        agent: String,
        command: String,
        reason: String,
        /// The tool the agent asked for (`Bash`, `Edit`…), as the service sent it.
        tool: String,
        /// The tool input, as the service sent it (`Null` when absent).
        input: serde_json::Value,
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
    /// A task an agent proposed (`propose_task`); `Decision::id` is the proposal id.
    TaskProposal {
        title: String,
        description: String,
        criteria: Vec<String>,
        proposed_by: String,
    },
    /// A workstream launch waits for the human (`launches` of the inbox). Its id is the task id;
    /// `task`/`project` of the decision are the workstream.
    LaunchApproval {
        title: String,
        /// Proposed orchestration; `None` = the project's default, or to choose.
        orchestration: Option<String>,
        /// The parent's new instructions on a relaunch.
        feedback: Option<String>,
    },
    /// A stall rule fired on a running execution (`alerts` of the inbox, spec §17). Its id is
    /// the alert id; the human reads it, acts elsewhere, or dismisses it.
    StuckAlert {
        rule: StallRule,
        /// The agent the human can message, when the service knows which one.
        agent: Option<String>,
        details: StallDetails,
    },
}

/// The stall rules without an LLM (spec §17, "Règles de blocage").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallRule {
    /// No durable event for a while on a running execution.
    NoProgress,
    /// The same tool or command error again and again in one step.
    RepeatedError,
    /// A loop starts its last allowed turn without an `approved` verdict.
    LoopNearMax,
}

/// What the rule saw; only the keys of the rule are set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StallDetails {
    pub minutes: Option<u32>,
    pub count: Option<u32>,
    pub error: Option<String>,
    pub iteration: Option<u32>,
    pub max_iterations: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub id: RequestId,
    pub execution: ExecutionId,
    /// Task the request belongs to (empty when the service could not tell).
    pub task: TaskId,
    pub task_title: String,
    pub project: ProjectId,
    /// Name of the project, empty when the service does not know it.
    pub project_name: String,
    pub step: StepId,
    pub minutes_ago: u32,
    pub body: DecisionBody,
    /// Set on the decisions of a workstream: shown under its parent task.
    pub link: Option<DecisionLink>,
    /// The decision waits for longer than the human-wait threshold (`stall_alerts`).
    pub overdue: bool,
}

impl Decision {
    /// The task the decision shows under: the parent of a workstream, else its own task.
    pub fn owner_task(&self) -> &TaskId {
        match &self.link {
            Some(link) if link.parent.found => &link.parent.task,
            _ => &self.task,
        }
    }

    /// The project of [`Self::owner_task`].
    pub fn owner_project(&self) -> &ProjectId {
        match &self.link {
            Some(link) if link.parent.found => &link.parent.project,
            _ => &self.project,
        }
    }

    /// The decision belongs to `task`, itself or through one of its workstreams.
    pub fn concerns(&self, task: &TaskId) -> bool {
        &self.task == task || self.owner_task() == task
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionScope {
    Once,
    /// Remembered for every agent of the project.
    Project,
    /// Remembered for this agent, in every project.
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
    Retry,
    Skip,
    Abort,
    /// Accept a task proposal (with the edits of the human) and create the task.
    AcceptProposal(ProposalEdits),
    DismissProposal,
}

/// What the human wrote in the proposal before accepting it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProposalEdits {
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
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
    /// The reviewer found the criterion not met.
    NotMet(String),
    ToVerify,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CriterionView {
    pub text: String,
    pub proof: Proof,
    pub checked: bool,
    /// What the reviewer said about it.
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictKind {
    Approved,
    ChangesRequested,
}

/// The reviewer's `verdict` artifact (`submit_verdict`).
#[derive(Debug, Clone, PartialEq)]
pub struct VerdictView {
    pub kind: VerdictKind,
    pub agent: String,
    /// What blocks, one sentence each.
    pub points: Vec<String>,
    pub criteria: Vec<CriterionView>,
}

/// A directory the agents worked in, for "Open in IDE / terminal".
#[derive(Debug, Clone, PartialEq)]
pub struct Worktree {
    pub repo: String,
    pub branch: Option<String>,
    pub path: String,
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
    /// Raw `summary.md`.
    pub summary_md: String,
    /// The reviewer's verdict; `None` when no agent submitted one (nothing is invented then).
    pub verdict: Option<VerdictView>,
    /// Criteria of the task; when a verdict exists they carry its answers.
    pub criteria: Vec<CriterionView>,
    pub worktrees: Vec<Worktree>,
    /// The save "Reject and roll back" goes back to (the latest checkpoint), if any.
    pub rollback: Option<Checkpoint>,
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

/// One MCP server of an agent, as a line to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpLine {
    pub name: String,
    /// `stdio`, `http` or `sse`.
    pub transport: String,
    /// The command line (`stdio`) or the URL.
    pub target: String,
}

/// An agent definition of the catalog, every field readable (the Agents screen).
#[derive(Debug, Clone, PartialEq)]
pub struct AgentDetail {
    pub name: String,
    pub scope: Scope,
    /// The YAML file, as the service reports it.
    pub file: String,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `(action, rule)` in the order of the spec: `edit_files`, `run_commands`...
    pub permissions: Vec<(String, String)>,
    pub user_settings: bool,
    /// `None`: the harness default set.
    pub tools_allow: Option<Vec<String>>,
    pub tools_deny: Vec<String>,
    pub skills: Vec<String>,
    pub mcp_servers: Vec<McpLine>,
    pub fallback: Option<String>,
    pub instructions: String,
    /// Validation diagnostics of the catalog about this file (translated by the service).
    pub diagnostics: Vec<String>,
    /// YAML fields the agent sets and its harness ignores (`HarnessKind::supports`).
    pub unsupported: Vec<String>,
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
pub struct ProjectSettings {
    pub id: ProjectId,
    pub home: String,
    pub repos: Vec<RepoSetting>,
    pub agents: Vec<AgentSetting>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatSummary {
    pub id: ChatId,
    pub title: String,
    /// `claude · sonnet`.
    pub agent: String,
    /// Name of the agent definition the chat runs (`chat` by default).
    pub agent_def: String,
    pub minutes_ago: u32,
}

/// What the human chose when opening a chat (§9). Empty fields take the `chat` agent's values.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewChat {
    /// Agent definition; `None` = the project's `chat` agent.
    pub agent: Option<String>,
    pub harness: Option<String>,
    pub model: Option<String>,
}

/// Where the images of a conversation are served from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AttachmentSource {
    Execution(ExecutionId),
    Chat(ChatId),
    /// The images of a task's description (`attachments/` next to the task).
    Task(ProjectId, TaskId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChange {
    Created,
    Modified,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatDetail {
    pub summary: ChatSummary,
    /// The conversation, as the service folds it from the chat journal.
    pub entries: Vec<TranscriptEntry>,
    /// The running session; `None` when it is stopped (the next message starts it again).
    pub live: Option<LiveSession>,
    /// File the agent is writing right now.
    pub writing: Option<String>,
    pub home: String,
    pub changed: Vec<(String, FileChange)>,
}

// ---------------------------------------------------------------- agent sessions and messages

/// One entry of a conversation with an agent (`honeypot_core::projection`, as the API sends it).
pub use honeypot_core::MessageDelivery;
pub use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
pub use lifecycle::{
    AgentRole, ExecutionSummary, LifecycleClient, QueueReason, QueuedStep, QuotaState, StepAgent,
    TaskInfo,
};
pub use task_attachments::{TaskAttachment, TaskAttachmentClient, UploadedAttachment};
pub use workstreams::{
    DecisionLink, Escalation, NewWorkstream, OpenQuestion, ParentRef, ProgressNote, RoutedQuestion,
    TaskWorkstreams, Workstream, WorkstreamClient,
};

/// A running agent session (`live` in the API).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveSession {
    /// A turn is running.
    pub busy: bool,
    pub accepts_images: bool,
    /// A message written during a turn waits for the turn end.
    pub queues_mid_turn: bool,
}

/// An agent of an execution that had a session (§6 "Mode chat").
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSession {
    /// Agent id (`dev-1`): the address of its messages and transcript.
    pub agent: String,
    /// Agent definition name (`dev`).
    pub name: String,
    pub step: String,
    pub harness: String,
    pub model: Option<String>,
    pub messages: usize,
    /// `None` when the agent is not running now.
    pub live: Option<LiveSession>,
}

/// One agent session read as a chat.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentTranscript {
    pub agent: String,
    pub live: Option<LiveSession>,
    pub entries: Vec<TranscriptEntry>,
}

/// An image the human pasted or picked, sent with a message.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageAttachment {
    /// File name, or `image-1.png` for a pasted image (display only).
    pub name: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// A message from the human to an agent or a chat: text and images.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutgoingMessage {
    pub text: String,
    pub images: Vec<ImageAttachment>,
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

// ---------------------------------------------------------------- closed tasks

/// A closed task (§8): out of the kanban and the task lists, it can be reopened.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedTask {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
    pub closed_at: Option<jiff::Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseOutcome {
    Freed,
    Kept,
    Failed,
}

/// One line of the report of a closed task: a worktree, the checkpoints, a branch or a session
/// folder of one execution, freed, kept (with the reason) or not freed (with the error).
/// `kind` and `reason` are the service's codes, translated by the screen.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ReleasedLine {
    pub kind: String,
    #[serde(default)]
    pub repo: Option<String>,
    pub target: String,
    pub outcome: ReleaseOutcome,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

// ---------------------------------------------------------------- the trait

/// Everything the UI needs from the service. Methods may block on the network: the UI reads
/// through [`cache::CachedClient`] (never blocks) and the shell runs writes off the UI thread.
pub trait ServiceClient:
    config::ConfigClient
    + LifecycleClient
    + WorkstreamClient
    + TaskAttachmentClient
    + Send
    + Sync
    + 'static
{
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>>;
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
    fn create_task(&self, request: NewTaskRequest) -> ClientResult<TaskId>;
    /// Title, description, criteria and dependency of a task, to fill the edit form.
    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields>;
    /// Saves the edit form of a task.
    fn update_task(&self, task: &TaskId, edit: TaskEdit) -> ClientResult<()>;
    /// Opens the launch of an execution for an existing task.
    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId>;
    /// Sorts the priorities of the "To do" column.
    fn reorder_todo(&self, project: &ProjectId, order: Vec<TaskId>) -> ClientResult<()>;
    /// Closed tasks of all projects, most recently closed first.
    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>>;
    /// Closes a finished task and frees its worktrees, checkpoints and merged branches; returns
    /// what was freed and what was kept. The service refuses while an execution is live.
    fn close_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>>;
    /// Puts a closed task back in the kanban.
    fn reopen_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<()>;

    /// Latest execution of a task, `None` if it never started.
    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>>;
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
    fn log(&self, execution: &ExecutionId) -> ClientResult<Vec<LogEntry>>;
    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData>;
    fn artifact(&self, execution: &ExecutionId, name: &str) -> ClientResult<String>;
    fn scratchpad(&self, execution: &ExecutionId) -> ClientResult<String>;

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

    /// Event stream (WebSocket in the real client). Each call returns a new receiver.
    fn subscribe(&self) -> Receiver<ServiceEvent>;
}
