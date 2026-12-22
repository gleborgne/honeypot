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

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    AgentRole, AgentRunStatus, ChatId, DeviceId, ExecutionId, ExecutionStatus, HarnessKind,
    ProjectId, RequestId, StepId, StepState, TaskId,
};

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

/// Global journal, minimal: whatever does not depend on any project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GlobalEvent {
    ProjectAdded {
        project: ProjectId,
        home_dir: PathBuf,
    },
    ProjectRemoved {
        project: ProjectId,
    },
    QuotaExhausted {
        harness: HarnessKind,
        account: Option<String>,
        /// Reset time announced by the harness, if known.
        resets_at: Option<Timestamp>,
    },
    QuotaRestored {
        harness: HarnessKind,
        account: Option<String>,
    },
    /// A mobile device was paired with the service (§12).
    DevicePaired {
        device: DeviceId,
        #[serde(default)]
        name: String,
    },
    DeviceRevoked {
        device: DeviceId,
    },
    /// Priority order of the To-do column (§8, drag and drop): `order` lists tasks from
    /// the most to the least urgent. Tasks it leaves out keep their creation order, after.
    TodoReordered {
        order: Vec<TaskId>,
    },
}

impl EventPayload for GlobalEvent {
    const SCHEMA_VERSION: u32 = 1;
}

/// Task journal (`tasks/<folder>/events.jsonl`): everything about one task. The task is
/// the journal's own; only the first event, [`TaskEvent::TaskCreated`], names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskEvent {
    TaskCreated {
        task: TaskId,
        title: String,
        /// Linked projects, the main one first; may be empty.
        #[serde(default)]
        projects: Vec<ProjectId>,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
        /// Link to a GitHub / Azure DevOps ticket pasted by hand.
        #[serde(default)]
        ticket_url: Option<String>,
        /// Task created from external content (prompt injection risk, §5).
        #[serde(default)]
        external_content: bool,
        /// The task is a workstream (§8 "Workstreams"): a child of a task of this or
        /// another project. Written once, here, in the child's journal only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<TaskParent>,
    },
    TaskUpdated {
        title: Option<String>,
        description: Option<String>,
        success_criteria: Option<Vec<String>>,
    },
    /// The linked projects changed (the main one first). They are the scope of the task:
    /// the folders and repositories its agents can use.
    ProjectsLinked {
        projects: Vec<ProjectId>,
    },
    /// The human confirmed the deletion. Everything the task owns outside its folder goes
    /// first, then the folder itself; a deletion cut by a crash is finished at startup.
    TaskDeleting,
    ExecutionCreated {
        execution: ExecutionId,
        /// The project whose configuration it runs with: the main one at launch time.
        project: ProjectId,
        orchestration: String,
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
    /// A supervisor created this workstream (`delegate_task`, §8) and its launch
    /// waits for the human (an inbox decision). Resolved by
    /// [`TaskEvent::WorkstreamLaunchResolved`].
    WorkstreamLaunchRequested {
        /// Orchestration proposed by the agent, or the project's default one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        orchestration: Option<String>,
        /// New instructions of the parent supervisor for a relaunch (`relaunch: true`);
        /// given to the new execution as the `parent_feedback.md` input.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
    },
    /// The human decided on a pending workstream launch: `execution` is the execution it
    /// started; `None` means refused (with an optional `reason`, given to the agent).
    WorkstreamLaunchResolved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution: Option<ExecutionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// An agent of a workstream execution sent a short progress note to the parent task
    /// (`report_progress`, §8). Journaled in the workstream only.
    WorkstreamProgressReported {
        execution: ExecutionId,
        /// Agent definition name (`dev`).
        agent: String,
        note: String,
    },
    /// The parent supervisor sent a message to the agents of the workstream's running
    /// `execution` (`message_task` or a repeated `delegate_task`, §8). Journaled in the
    /// workstream.
    WorkstreamMessageSent {
        execution: ExecutionId,
        /// Agent definition name of the parent supervisor.
        from: String,
        text: String,
    },
    /// An agent of the workstream asked the parent supervisor a question (`ask_parent`,
    /// §8 "Questions from a workstream"). The question is the human request `request` of
    /// `execution` (kind `ask_parent`); its answer is journaled there too.
    WorkstreamQuestionAsked {
        execution: ExecutionId,
        request: RequestId,
        /// Agent definition name of the asking agent.
        agent: String,
        question: String,
    },
    /// The question now waits for the human (inbox, under the parent task).
    WorkstreamQuestionEscalated {
        request: RequestId,
        reason: QuestionEscalation,
        /// Note of the supervisor that handed it over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// The question got its (first) answer.
    WorkstreamQuestionAnswered {
        request: RequestId,
        /// Agent definition name of the parent supervisor; `None` = the human.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        answer: String,
    },
    /// The human dismissed a stall alert of `execution` (spec §17, "Règles de blocage").
    /// `alert` is the alert id: a new occurrence of the situation has another id and
    /// shows again.
    StallAlertDismissed {
        execution: ExecutionId,
        alert: String,
    },
}

/// Project journal: its free chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProjectEvent {
    /// A free chat (§9) was opened: an agent session on the project outside any execution.
    ChatCreated {
        chat: ChatId,
        harness: HarnessKind,
        model: Option<String>,
        /// Agent definition the chat runs (`chat` by default).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        /// Title shown in the chat list (the first message, shortened).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
}

/// Why a workstream question went to the human.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionEscalation {
    /// The parent supervisor handed it over (`escalate_question`).
    Supervisor,
    /// No parent supervisor answered in time.
    Timeout,
    /// No parent supervisor was running.
    NoSupervisor,
}

/// When a workstream starts (§8, `delegate_task` parameter `start`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkstreamStart {
    /// Launched (or offered for launch) at once.
    #[default]
    Now,
    /// A follow-up: launched (or offered for launch) once the parent task's own run
    /// succeeded.
    AfterParent,
}

impl WorkstreamStart {
    pub fn is_now(&self) -> bool {
        *self == Self::Now
    }
}

/// The parent of a workstream (§8): the task it is part of and, when a supervisor
/// created it with `delegate_task`, the execution and agent that did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskParent {
    pub project: ProjectId,
    pub task: TaskId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    /// Agent definition name (`dev`) of the supervisor that delegated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The supervisor's idempotence key (a short slug, unique per parent task).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "WorkstreamStart::is_now")]
    pub start: WorkstreamStart,
    /// Artifacts of the parent execution copied into the workstream's executions as
    /// attachments (a snapshot taken at launch).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
}

impl TaskParent {
    /// A parent link made by hand (no supervisor, no key).
    pub fn manual(project: ProjectId, task: TaskId) -> Self {
        Self {
            project,
            task,
            execution: None,
            agent: None,
            key: None,
            start: WorkstreamStart::Now,
            inputs: Vec::new(),
        }
    }
}

impl EventPayload for TaskEvent {
    const SCHEMA_VERSION: u32 = 1;
}

impl EventPayload for ProjectEvent {
    /// Version 2: the tasks left for their own journals ([`TaskEvent`]). Journals of
    /// version 1 are converted as a whole by the store, not event by event.
    const SCHEMA_VERSION: u32 = 2;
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
    },
    /// The execution waits for a human: review gate, question, `ask_human`,
    /// loop at its maximum, step failure.
    HumanRequested {
        request: RequestId,
        step: StepId,
        kind: HumanRequestKind,
        #[serde(default)]
        prompt: String,
    },
    /// Human answer or verdict.
    HumanAnswered {
        request: RequestId,
        answer: HumanAnswer,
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
    },
    /// The harness told the id of its session (to resume it later: free chats).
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
    },
    /// An agent went queued, running, asleep, succeeded or failed.
    AgentStatusChanged {
        step: StepId,
        agent: String,
        status: AgentRunStatus,
    },
    /// A human wrote to a running agent (text, plus images stored in the data folder).
    HumanMessage {
        step: StepId,
        agent: String,
        /// Message id, unique in the journal.
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
        delivery: MessageDelivery,
    },
    /// A message held for the next turn ([`MessageDelivery::NextTurn`]) was sent.
    HumanMessageDelivered {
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
    },
    /// The agent finished a turn and waits for input.
    AgentTurnCompleted {
        step: StepId,
        agent: String,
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

/// An image attached to a [`ExecutionEvent::HumanMessage`]. The bytes live in the data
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

/// When a human message reaches the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageDelivery {
    /// Sent to the session at once (between turns, or mid-turn when the harness takes it).
    Immediate,
    /// The harness cannot take input during a turn: sent when the running turn ends.
    NextTurn,
}

/// Where the agents of an execution work (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkMode {
    /// One git worktree (and branch) per selected repository.
    Worktree,
    /// Directly on the repository's current branch.
    CurrentBranch,
}

/// One repository of an execution's workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRepo {
    pub name: String,
    /// Branch the agents work on, when known.
    #[serde(default)]
    pub branch: Option<String>,
    /// Directory the agents work in (the repository, or its worktree).
    pub workdir: PathBuf,
}

/// One repository of a named worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRepo {
    pub name: String,
    pub branch: String,
    pub workdir: PathBuf,
    /// Commit the branch starts from.
    pub base: String,
}

impl From<&WorktreeRepo> for WorkspaceRepo {
    fn from(repo: &WorktreeRepo) -> Self {
        Self {
            name: repo.name.clone(),
            branch: Some(repo.branch.clone()),
            workdir: repo.workdir.clone(),
        }
    }
}

impl EventPayload for ExecutionEvent {
    /// Version 2: "allow always" carries its scope (`allow_always_project` /
    /// `allow_always_agent`) instead of the bare `allow_always` of version 1.
    const SCHEMA_VERSION: u32 = 2;

    fn upgrade(from: u32, mut raw: serde_json::Value) -> Result<serde_json::Value, UpgradeError> {
        match from {
            1 => {
                // Version 1 learned "allow always" for the agent that asked (by name).
                if raw.get("type").and_then(|t| t.as_str()) == Some("permission_answered")
                    && let Some(decision) = raw.get_mut("decision")
                    && decision.as_str() == Some("allow_always")
                {
                    *decision = serde_json::Value::from("allow_always_agent");
                }
                Ok(raw)
            }
            v if v == Self::SCHEMA_VERSION => Ok(raw),
            _ => Err(UpgradeError::Unsupported {
                found: from,
                current: Self::SCHEMA_VERSION,
            }),
        }
    }
}

/// Answer to a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    AllowOnce,
    /// Allow, and remember the rule for every agent of the project
    /// (`learned_permissions` of `project.yaml`, spec §5).
    AllowAlwaysProject,
    /// Allow, and remember the rule for this agent (`learned_permissions` of its YAML).
    AllowAlwaysAgent,
    Deny,
}

/// Where an "allow always" answer is remembered (spec §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnScope {
    /// `learned_permissions` of the project's `project.yaml`: every agent of the project.
    Project,
    /// `learned_permissions` of the agent's definition.
    Agent,
}

impl PermissionDecision {
    /// The request goes through (once or always).
    pub fn is_allow(self) -> bool {
        !matches!(self, Self::Deny)
    }

    /// Where the rule is remembered, for an "allow always" answer.
    pub fn learn_scope(self) -> Option<LearnScope> {
        match self {
            Self::AllowAlwaysProject => Some(LearnScope::Project),
            Self::AllowAlwaysAgent => Some(LearnScope::Agent),
            Self::AllowOnce | Self::Deny => None,
        }
    }
}

/// Why an execution waits for a human (§8, kanban mapping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanRequestKind {
    /// `human_gate` of type `review`: the card goes to "To review".
    Review,
    /// `human_gate` of type `question`.
    Question,
    /// The agent called the `ask_human` tool.
    AskHuman,
    /// An agent of a workstream called `ask_parent`: the parent supervisor answers
    /// first, the human when it cannot (§8 "Questions from a workstream").
    AskParent,
    /// A loop reached its maximum number of iterations.
    LoopMax,
    /// A step failed: retry, skip or abort?
    StepFailure,
}

impl HumanRequestKind {
    /// Execution status while a request of this kind is pending.
    pub fn waiting_status(self) -> ExecutionStatus {
        match self {
            Self::Review => ExecutionStatus::WaitingReview,
            Self::Question
            | Self::AskHuman
            | Self::AskParent
            | Self::LoopMax
            | Self::StepFailure => ExecutionStatus::WaitingAnswer,
        }
    }
}

/// Human answer to a [`ExecutionEvent::HumanRequested`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HumanAnswer {
    /// Review approved.
    Approve {
        #[serde(default)]
        comment: Option<String>,
    },
    /// Review rejected: the feedback goes to `human_feedback.md` (`on_reject`).
    Reject { feedback: String },
    /// Free-text answer to a question.
    Reply { text: String },
    /// Run the step (or loop) again.
    Retry,
    /// Skip the step and continue.
    Skip,
    /// Stop the execution.
    Abort,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_roundtrip() {
        let env = EventEnvelope {
            v: TaskEvent::SCHEMA_VERSION,
            seq: 1,
            ts: Timestamp::UNIX_EPOCH,
            event: TaskEvent::TaskCreated {
                task: TaskId::from("t1"),
                title: "Add login".into(),
                description: String::new(),
                success_criteria: vec!["Tests pass".into()],
                ticket_url: None,
                external_content: false,
                projects: vec![],
                parent: None,
            },
        };
        let line = serde_json::to_string(&env).unwrap();
        assert!(line.contains(r#""type":"task_created""#));
        assert!(!line.contains("parent"), "{line}");
        let back: EventEnvelope<TaskEvent> = serde_json::from_str(&line).unwrap();
        assert_eq!(back, env);
    }

    #[test]
    fn a_workstream_names_its_parent() {
        let event = TaskEvent::TaskCreated {
            task: TaskId::from("child"),
            title: "Show the new field".into(),
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
            projects: vec![],
            parent: Some(TaskParent {
                project: ProjectId::from("api"),
                task: TaskId::from("mother"),
                execution: Some(ExecutionId::from("e1")),
                agent: Some("lead".into()),
                key: Some("website".into()),
                start: WorkstreamStart::AfterParent,
                inputs: vec!["api_contract".into()],
            }),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["parent"]["project"], "api");
        assert_eq!(json["parent"]["agent"], "lead");
        assert_eq!(json["parent"]["start"], "after_parent");
        let back: TaskEvent = serde_json::from_value(json).unwrap();
        assert_eq!(back, event);
        // A line written before workstreams existed still reads.
        let old: TaskEvent = serde_json::from_value(serde_json::json!({
            "type": "task_created", "task": "t1", "title": "Old"
        }))
        .unwrap();
        assert!(matches!(old, TaskEvent::TaskCreated { parent: None, .. }));
    }

    #[test]
    fn v1_allow_always_is_upgraded_to_the_agent_scope() {
        let raw = serde_json::json!({
            "type": "permission_answered",
            "request": "r1",
            "decision": "allow_always",
        });
        let upgraded = ExecutionEvent::upgrade(1, raw).unwrap();
        let event: ExecutionEvent = serde_json::from_value(upgraded).unwrap();
        assert_eq!(
            event,
            ExecutionEvent::PermissionAnswered {
                request: RequestId::from("r1"),
                decision: PermissionDecision::AllowAlwaysAgent,
            }
        );
        // Other decisions and other events pass through unchanged.
        let once = serde_json::json!({
            "type": "permission_answered", "request": "r2", "decision": "allow_once",
        });
        assert_eq!(ExecutionEvent::upgrade(1, once.clone()).unwrap(), once);
        assert!(ExecutionEvent::upgrade(99, once).is_err());
    }

    #[test]
    fn learn_scope_of_each_decision() {
        assert_eq!(PermissionDecision::AllowOnce.learn_scope(), None);
        assert_eq!(PermissionDecision::Deny.learn_scope(), None);
        assert!(!PermissionDecision::Deny.is_allow());
        assert_eq!(
            PermissionDecision::AllowAlwaysProject.learn_scope(),
            Some(LearnScope::Project)
        );
        assert_eq!(
            serde_json::to_value(PermissionDecision::AllowAlwaysAgent).unwrap(),
            "allow_always_agent"
        );
    }
}
