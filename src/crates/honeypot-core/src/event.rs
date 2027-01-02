//! Journal events (spec §3, "Event journal").
//!
//! One JSONL line = one [`EventEnvelope`]. The envelope carries the schema version `v`,
//! a sequence number and a timestamp. The content depends on the journal:
//! [`GlobalEvent`], [`ProjectEvent`], [`TaskEvent`] or [`ExecutionEvent`].
//!
//! Adding a variant (or an optional `#[serde(default)]` field) is backward compatible
//! and does not change `SCHEMA_VERSION`. Renaming or reshaping an existing event does:
//! bump the version and convert the old shape in [`EventPayload::upgrade`].
//!
//! Atomicity rule: one event = one line in a single file.

use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::accounts::AccountRef;
use crate::agent_review::RemarkRef;
use crate::answered::DeviceRef;
use crate::code::CodeStart;
use crate::session::{ContextUse, SessionSettings};
use crate::{
    Actor, AgentRef, AgentRole, AgentRunStatus, DocumentKind, ExecutionId, ExecutionStatus,
    GroupId, HarnessKind, ItemSpec, ItemStatus, LaunchEnd, Progress, ProjectId, RequestId, RunsOn,
    StepId, StepState, TaskId, TokenUsage,
};

mod account;
mod agent_review;
mod background;
mod batches;
mod delivered;
mod document_questions;
mod document_tries;
mod execution_upgrade;
mod gate;
mod global;
mod human;
mod mail;
mod permission;
mod point_mark;
mod points;
mod project;
mod repos;
mod review_seen;
mod run_origin;
pub mod team;
mod update;

pub use account::{AccountSwitched, AgentOutOfCredit, SwitchCause};
pub use agent_review::{
    AgentReviewChange, AgentReviewEvent, DecidedRemark, ReviewDone, ReviewStarted,
};
pub use background::{
    BackgroundCommand, BackgroundCommandChanged, BackgroundKind, BackgroundStatus,
};
pub use batches::{BatchClosed, BatchNoted};
pub use delivered::{Delivery, WorkDelivered};
pub use document_questions::{
    AnswerDelivery, DocumentAnswerDelivery, DocumentDiscussed, DocumentQuestion,
    DocumentQuestionAnswered, MAX_OPTIONS, MAX_QUESTIONS, QuestionOption,
};
pub use document_tries::{DocumentTry, DocumentTryAnswered, MAX_TRIES, TryPlace, TryVerdict};
pub use gate::{
    EditedFile, FileChange, GateAnswered, GateOpened, HandCommit, HandEdits, NoteLines, NoteSide,
    RepoEdits, RepoMark, ReviewNote,
};
pub use global::GlobalEvent;
pub use human::{
    AnswerSource, HumanAnswer, HumanRequestKind, MessageDelivery, ReplySuggested, SourceKind,
};
pub use mail::{AgentMailSent, MailOutcome};
pub use permission::{LearnScope, PermissionDecision};
pub use point_mark::{PointEdge, PointMark};
pub use points::{
    PlaceLines, PointChange, PointChanged, PointPlace, PointPromise, PointsOrdered, PointsPromised,
    PointsReceived, PointsSending, PointsTo, TaskFollows,
};
pub use project::ProjectEvent;
pub use repos::{WorkMode, WorkspaceRepo, WorktreeRepo};
pub use review_seen::{OpenChoice, OpenPoints, ReviewSeen};
pub use run_origin::RunOrigin;
pub use update::{TaskUpdate, TaskUpdateKind};

/// Envelope shared by all journal lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope<E> {
    /// Schema version of `event` at write time.
    pub v: u32,
    /// Sequence number within the file, starting at 1.
    pub seq: u64,
    pub ts: Timestamp,
    pub event: E,
}

/// Contract of a storable event type.
///
/// `upgrade` converts an old format (raw JSON) to the current format.
/// This way a new HoneyPot version can always read old journals.
pub trait EventPayload: Serialize + DeserializeOwned {
    /// Current schema version of this event type.
    const SCHEMA_VERSION: u32;

    /// Converts an event written in version `from` to the current version.
    /// Default: no known conversion, only the current version is accepted.
    fn upgrade(from: u32, raw: serde_json::Value) -> Result<serde_json::Value, UpgradeError> {
        if from == Self::SCHEMA_VERSION {
            Ok(raw)
        } else {
            Err(UpgradeError::Unsupported {
                found: from,
                current: Self::SCHEMA_VERSION,
            })
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpgradeError {
    #[error("unsupported schema version {found} (current version: {current})")]
    Unsupported { found: u32, current: u32 },
}

/// Task journal (`tasks/<folder>/events.jsonl`): everything about one task. The task is
/// the journal's own; only the first event, [`TaskEvent::TaskCreated`], names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskEvent {
    SummaryEdited(crate::edition::Edition),
    TaskCreated {
        task: TaskId,
        title: String,
        /// Linked projects, the main one first; may be empty.
        #[serde(default)]
        projects: Vec<ProjectId>,
        /// Linked groups: the task covers every project inside them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        groups: Vec<GroupId>,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
        /// Link to a GitHub / Azure DevOps ticket, pasted by hand or imported.
        #[serde(default)]
        ticket_url: Option<String>,
        /// Task created from external content (prompt injection risk, §5).
        #[serde(default)]
        external_content: bool,
    },
    /// A human note, or a new text for the one `replaces` names. The sequence number of the
    /// first event is its id for ever; those of its edits are other names for it.
    PointAdded {
        text: String,
        review: bool,
        replaces: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<Box<PointPlace>>,
        /// The point of the task this one follows that it takes over: see `TaskFollows`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        came_from: Option<u64>,
        /// The remark of a reviewer it was made from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remark: Option<RemarkRef>,
    },
    /// The human takes back a point nobody took yet. Now `PointChange::Withdrawn`.
    PointRemoved {
        id: u64,
    },
    PointChanged(PointChanged),
    PointsOrdered(PointsOrdered),
    PointsPromised(PointsPromised),
    PointsReceived(PointsReceived),
    TaskFollows(TaskFollows),
    /// `ids` went to `execution`. With `sending` nothing went out yet: `ids` is empty, and
    /// `execution` too when no run exists. With `settles` and no `ids`, nothing went out at all.
    PointsSubmitted {
        ids: Vec<u64>,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sending: Option<PointsSending>,
        /// The key of the intention that ends here.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settles: Option<String>,
    },
    TaskUpdated {
        title: Option<String>,
        description: Option<String>,
        success_criteria: Option<Vec<String>>,
    },
    /// The linked projects (the main one first) and groups changed. They are the scope of the
    /// task: the folders and repositories its agents can use.
    ProjectsLinked {
        projects: Vec<ProjectId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        groups: Vec<GroupId>,
    },
    /// The human confirmed the deletion. Everything the task owns outside its folder goes
    /// first, then the folder itself; a deletion cut by a crash is finished at startup.
    TaskDeleting,
    ExecutionCreated {
        execution: ExecutionId,
        /// The project whose configuration it runs with: the main one at launch time.
        project: ProjectId,
        orchestration: String,
        /// Set when an agent of another run of the task started it (`start_run`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<RunOrigin>,
        /// The first words of the human, when they opened a conversation with one more agent: it
        /// answers them, it does not do the whole task.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat: Option<String>,
    },
    /// "B waits for A" (§8): the task cannot start before `depends_on` is done.
    TaskDependencyAdded {
        depends_on: TaskId,
    },
    TaskDependencyRemoved {
        depends_on: TaskId,
    },
    /// Launch the task at `at` (§8, "lancement programmé").
    LaunchScheduled {
        at: Timestamp,
        orchestration: String,
        mode: WorkMode,
        /// Selected repositories; `None` = every repository of the project.
        #[serde(default)]
        repos: Option<Vec<String>>,
        /// The review the human chose to end with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<LaunchEnd>,
        /// The points to add to the request.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        points: Vec<u64>,
        /// An agent reviews the work when it is ready.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        agent_review: bool,
        /// The commits to start from; elsewhere, what the copy of this machine is on.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        code: Vec<CodeStart>,
    },
    /// The scheduled launch is withdrawn (started, or cancelled by the human).
    LaunchUnscheduled {
        #[serde(default)]
        reason: Option<String>,
    },
    /// An agent proposed a task (`propose_task`); it waits in the inbox until the human
    /// accepts or dismisses it ([`TaskEvent::TaskProposalResolved`]).
    TaskProposed {
        proposal: String,
        execution: ExecutionId,
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
        /// Agent that made the proposal.
        proposed_by: String,
        step: StepId,
    },
    /// The human dealt with a proposal: `accepted_as` is the task it became, `None` when
    /// the proposal was dismissed.
    TaskProposalResolved {
        proposal: String,
        #[serde(default)]
        accepted_as: Option<TaskId>,
    },
    /// The human closed the task (§8, "Fermer une tâche"): it leaves the kanban and the
    /// default lists; its executions, artifacts and journals stay. Every execution of
    /// the task was finished. The time is the envelope's.
    TaskClosed,
    /// The human reopened a closed task: it is back in the kanban.
    TaskReopened,
    /// The human put the task aside: it waits for them, or it is over, and they do not want to
    /// see it now. It wakes up at `until`, or when they act on it again.
    TaskSnoozed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<Timestamp>,
    },
    /// The human took the task back among the others.
    TaskUnsnoozed,
    /// The human keeps the task at hand, right after what waits for them.
    TaskPinned,
    TaskUnpinned,
    /// Events of the former workstreams (child tasks delegated to other projects). They are
    /// no longer written; old journals still read, and these lines change nothing.
    #[serde(
        alias = "workstream_launch_requested",
        alias = "workstream_launch_resolved",
        alias = "workstream_progress_reported",
        alias = "workstream_message_sent",
        alias = "workstream_question_asked",
        alias = "workstream_question_escalated",
        alias = "workstream_question_answered"
    )]
    Retired {},
    /// The human dismissed a stall alert of `execution` (spec §17, "Règles de blocage").
    /// `alert` is the alert id: a new occurrence of the situation has another id and
    /// shows again.
    StallAlertDismissed {
        execution: ExecutionId,
        alert: String,
    },
    /// The human wrote to the task, or its concierge wrote to the human. A message for one
    /// agent is in the journal of its run ([`ExecutionEvent::HumanMessage`]).
    MessagePosted {
        id: String,
        by: Actor,
        text: String,
        /// The concierge has to find who it is for: it waits until [`Self::MessageSettled`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        to_sort: bool,
    },
    /// A message to sort was answered, handed to an agent, or given back to the human.
    MessageSettled {
        id: String,
    },
    /// A new version of a document. Its text was written before this line.
    DocumentPublished {
        /// Name of the document, unique in the task (`audit`).
        document: String,
        #[serde(default)]
        kind: DocumentKind,
        title: String,
        summary: String,
        version: u32,
        by: Actor,
        /// Items added or renamed. Those left out stay.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        items: Vec<ItemSpec>,
        /// The run whose result it is. Absent: the one of its author.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution: Option<ExecutionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepId>,
        /// The code the author had before its eyes: a commit, or the id of a tree.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        /// Every question this version leaves open. One answered before keeps its answer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        questions: Vec<DocumentQuestion>,
        /// Everything this version leaves to try: see [`DocumentTry`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tries: Vec<DocumentTry>,
    },
    DocumentQuestionAnswered(DocumentQuestionAnswered),
    DocumentAnswerDelivery(DocumentAnswerDelivery),
    DocumentDiscussed(DocumentDiscussed),
    DocumentTryAnswered(DocumentTryAnswered),
    ItemUpdated {
        document: String,
        item: String,
        status: ItemStatus,
        by: Actor,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// The agent now in charge. Absent: unchanged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<AgentRef>,
    },
    ItemCommented {
        document: String,
        item: String,
        text: String,
        by: Actor,
    },
    BatchClosed(Box<BatchClosed>),
    BatchNoted(BatchNoted),
    AgentReview(AgentReviewEvent),
    /// The human answered the team offered for this version of a plan. The offer never returns
    /// for it.
    TeamAnswered {
        document: String,
        version: u32,
        /// Several agents, or one.
        start: bool,
    },
    /// The work of a branch was merged, or proposed as a pull request.
    WorkDelivered(WorkDelivered),
}

impl EventPayload for TaskEvent {
    /// Version 2: the logbook ([`BatchClosed`], [`BatchNoted`]). Version 3: the review by an
    /// agent ([`AgentReviewEvent`]). Version 4 adds SummaryEdited. Version 5: the tries
    /// ([`DocumentTry`]) and [`WorkDelivered`]. Earlier lines are unchanged.
    const SCHEMA_VERSION: u32 = 5;

    fn upgrade(from: u32, raw: serde_json::Value) -> Result<serde_json::Value, UpgradeError> {
        match from {
            1..=Self::SCHEMA_VERSION => Ok(raw),
            found => Err(UpgradeError::Unsupported {
                found,
                current: Self::SCHEMA_VERSION,
            }),
        }
    }
}

/// Execution journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExecutionEvent {
    /// First event: the **frozen** config (resolved orchestration, agents, permissions).
    Started {
        task: TaskId,
        resolved_config: serde_json::Value,
    },
    StepStateChanged {
        step: StepId,
        state: StepState,
        #[serde(default)]
        reason: Option<String>,
    },
    /// Complete agent message, at end of turn (streaming deltas are not stored).
    AgentMessage {
        step: StepId,
        agent: String,
        text: String,
    },
    ToolCall {
        step: StepId,
        agent: String,
        tool: String,
        input: serde_json::Value,
        /// Harness id of the call, matched by [`ExecutionEvent::ToolResult`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call_id: Option<String>,
    },
    ArtifactWritten {
        step: StepId,
        name: String,
    },
    /// Checkpoint created before a step that can write (§8).
    Checkpoint {
        step: StepId,
        repo: String,
        git_ref: String,
    },
    /// Lifecycle status set by the engine: queued, running, paused (quota),
    /// interrupted, succeeded, failed, cancelled.
    ///
    /// The waiting statuses are normally **derived** from pending human requests
    /// (see `ExecutionState::status`), but an explicit one is honored.
    StatusChanged {
        status: ExecutionStatus,
        #[serde(default)]
        reason: Option<String>,
    },
    /// An agent asks for permission to use a tool.
    PermissionRequested {
        request: RequestId,
        step: StepId,
        agent: String,
        tool: String,
        #[serde(default)]
        input: serde_json::Value,
    },
    PermissionAnswered {
        request: RequestId,
        decision: PermissionDecision,
        /// The phone the answer came from. Absent: the PC.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<DeviceRef>,
    },
    /// The execution waits for a human: review gate, question, `ask_human`,
    /// loop at its maximum, step failure.
    HumanRequested {
        request: RequestId,
        step: StepId,
        kind: HumanRequestKind,
        #[serde(default)]
        prompt: String,
        /// The agent that asks. Absent when the run itself asks (gate, failure).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        /// Answers the agent suggests.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: Vec<String>,
        /// The files a gate shows that nobody wrote. The screens say so instead of showing nothing.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<String>,
    },
    /// Human answer or verdict.
    HumanAnswered {
        request: RequestId,
        answer: HumanAnswer,
        /// Absent: the human. The concierge may answer a question of an agent.
        #[serde(default, skip_serializing_if = "Actor::is_human")]
        by: Actor,
        /// Where the concierge read the answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<AnswerSource>,
        /// The phone the answer came from. Absent: the PC.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<DeviceRef>,
        /// The id of the message that answered: see [`crate::sent`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// The code of `repo` was restored to a checkpoint ("undo this step").
    CheckpointRestored {
        step: StepId,
        repo: String,
        git_ref: String,
        /// Safety snapshot taken just before the restore (to undo the undo).
        #[serde(default)]
        safety_ref: Option<String>,
    },

    // --- Agent sessions as a chat (§6 "Mode chat", §9) ---------------------------------
    // `agent` is the id of the running agent (`dev-1`), the key of its transcript.
    /// An agent session started (one per harness session, retries included).
    AgentSessionStarted {
        step: StepId,
        agent: String,
        /// Agent definition name (`dev`).
        name: String,
        harness: HarnessKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// Account of the harness. `None`: the sign-in of the machine.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountRef>,
        /// The conversation could not follow to this account: a new one, told what was done.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        handover: bool,
    },
    AccountSwitched(AccountSwitched),
    AgentOutOfCredit(AgentOutOfCredit),
    /// The harness told the id of its session, to resume it later.
    HarnessSessionId {
        step: StepId,
        agent: String,
        session_id: String,
    },
    /// An agent of the execution was created (step agent, supervisor or sub-agent). `agent`
    /// is its running id (`dev-1`). With [`ExecutionEvent::AgentStatusChanged`] this is
    /// what the cockpit lanes are rebuilt from once the execution is over.
    AgentRegistered {
        step: StepId,
        agent: String,
        /// Agent definition name (`dev`).
        name: String,
        role: AgentRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
        /// Running id of the agent that created it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        /// Short name its parent gave it ("query audit").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// Named worktree it works in. Absent: the workspace of the run.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<String>,
        /// The key its parent gave it: asking twice never creates two agents.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        /// What its parent asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        /// Its parent can finish without it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        optional: bool,
        /// Its parent wants its result before its other agents end.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        early_result: bool,
        /// Its parent asked for one piece of work: once it succeeds, it leaves the lists.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        worker: bool,
        /// What its parent chose instead of what the profile says.
        #[serde(default, skip_serializing_if = "RunsOn::is_empty")]
        runs_on: RunsOn,
    },
    /// An agent went queued, running, asleep, succeeded or failed.
    AgentStatusChanged {
        step: StepId,
        agent: String,
        status: AgentRunStatus,
    },
    /// Where an agent is in its own work: its harness's to-do list, or what it reported.
    AgentProgress {
        step: StepId,
        agent: String,
        progress: Progress,
        /// Short name the agent takes, when nobody gave it one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// The human gave an agent another name. The agent keeps it.
    AgentRenamed {
        step: StepId,
        agent: String,
        label: String,
    },
    /// A human message starts a new request at a turn boundary.
    AgentPlanReset {
        step: StepId,
        agent: String,
        message: String,
    },
    /// The agent finished its request successfully.
    AgentPlanFinished {
        step: StepId,
        agent: String,
    },
    /// The human, or the concierge for them, wrote to a running agent (text, plus images
    /// stored in the data folder).
    HumanMessage {
        step: StepId,
        agent: String,
        /// Message id, unique in the journal.
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
        delivery: MessageDelivery,
        #[serde(default, skip_serializing_if = "Actor::is_human")]
        by: Actor,
    },
    /// A message held for the next turn ([`MessageDelivery::NextTurn`]) was sent.
    HumanMessageDelivered {
        step: StepId,
        agent: String,
        message: String,
    },
    /// The human changed the text of a message that was still waiting.
    HumanMessageEdited {
        step: StepId,
        agent: String,
        message: String,
        text: String,
    },
    /// The human took back a message that was still waiting.
    HumanMessageRemoved {
        step: StepId,
        agent: String,
        message: String,
    },
    /// Result of a tool call (output truncated by the engine).
    ToolResult {
        step: StepId,
        agent: String,
        call_id: String,
        #[serde(default)]
        output: serde_json::Value,
        #[serde(default)]
        is_error: bool,
        /// The pictures it gave back, taken out of `output`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// Pictures the agent put in its answer.
    AgentImages {
        step: StepId,
        agent: String,
        attachments: Vec<Attachment>,
    },
    /// The agent finished a turn and waits for input.
    AgentTurnCompleted {
        step: StepId,
        agent: String,
        /// What this turn cost. Absent: the harness did not say, which is not zero.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<TokenUsage>,
    },
    /// Not something the agent did.
    ReplySuggested(ReplySuggested),
    /// The human stopped the running turn: the agent waits for a message. `waiting` are the
    /// messages it was sent but had not read, which wait again.
    AgentTurnStopped {
        step: StepId,
        agent: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        waiting: Vec<String>,
    },
    /// The human changed the settings of the session (all of them, not only the change).
    AgentSettingsChanged {
        step: StepId,
        agent: String,
        settings: SessionSettings,
    },
    /// What the context of the agent holds now, as its harness reported it.
    AgentContext {
        step: StepId,
        agent: String,
        context: ContextUse,
    },
    /// The harness replaced the older messages of the conversation with a summary.
    ConversationCompacted {
        step: StepId,
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens_before: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens_after: Option<u64>,
    },
    BackgroundCommandChanged(BackgroundCommandChanged),
    /// The agent worked for long without saying where it is: HoneyPot asked it.
    AgentReminded {
        step: StepId,
        agent: String,
        /// Its actions since its last news.
        actions: u32,
    },
    /// The harness is not signed in to its account. What it was asked is kept here, to ask it
    /// again after the sign-in.
    AgentSignedOut {
        step: StepId,
        agent: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// Error reported by the agent session.
    AgentError {
        step: StepId,
        agent: String,
        message: String,
    },
    /// Where the agents work, written once the workspace is prepared (§8).
    WorkspacePrepared {
        mode: WorkMode,
        repos: Vec<WorkspaceRepo>,
    },
    /// An agent asked for a named worktree. Written before the worktree exists, so a crash
    /// never leaves a folder or a branch the journal does not know.
    WorktreeCreated {
        /// Unique in the task.
        name: String,
        /// Running id of the agent that asked.
        #[serde(default)]
        agent: Option<String>,
        repos: Vec<WorktreeRepo>,
    },
    /// The worktree does not exist any more: its creation failed, or nobody used it.
    WorktreeRemoved {
        name: String,
    },
    /// Everything the worktree holds is merged into the files of another agent. Its folder
    /// is gone, its branch stays until the task is deleted.
    WorktreeIntegrated {
        name: String,
        /// Running id of the agent that merged it.
        #[serde(default)]
        agent: Option<String>,
    },
    /// An agent wrote to an agent of this run.
    AgentMailSent(AgentMailSent),
    /// What became of the message `message`. A run that ends settles all of them.
    AgentMailSettled {
        message: String,
        outcome: MailOutcome,
    },
    /// No answer came in time to the request `message`. It may still come.
    AgentMailOverdue {
        message: String,
    },
    /// An agent left a short update for the human.
    TaskUpdate(TaskUpdate),
    /// A `human_gate` waits: the code as it is then.
    GateOpened(GateOpened),
    /// The code changed by hand while a gate waited.
    HandEdits(HandEdits),
    /// A `human_gate` is answered: the code the human saw, and their comments. The answer
    /// itself follows, in `HumanAnswered`.
    GateAnswered(GateAnswered),
    /// The code when an agent started or finished a point.
    PointMarked(PointMark),
    /// What happens to the agents of a team, beside their work.
    Team(team::TeamEvent),
    /// Requests nobody will answer any more: their step was cancelled or rewound.
    RequestsWithdrawn {
        requests: Vec<RequestId>,
        #[serde(default)]
        reason: Option<String>,
    },
    /// The human went back before step `to` (§8, "revenir avant l'étape X"): the code
    /// was restored to its checkpoint (see the `CheckpointRestored` events that follow)
    /// and the execution runs again from there. Earlier events stay as they are.
    Rewound {
        to: StepId,
        /// The rewind went through although other executions share the branch.
        #[serde(default)]
        forced: bool,
    },
}

/// An image of a conversation: sent by the human, given back by a tool, or drawn by the agent. The bytes live in the data
/// folder (`attachments/<file>` next to the journal), never in the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub media_type: String,
    /// Size in bytes.
    pub size: u64,
    /// File name in the attachments folder.
    pub file: String,
}

#[cfg(test)]
mod tests;
