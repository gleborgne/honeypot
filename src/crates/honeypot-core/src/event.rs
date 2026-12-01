//! Journal events (spec §3, "Event journal").
//!
//! One JSONL line = one [`EventEnvelope`]. The envelope carries the schema version `v`,
//! a sequence number and a timestamp. The content depends on the journal:
//! [`GlobalEvent`], [`ProjectEvent`] or [`ExecutionEvent`].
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
    ChatId, DeviceId, ExecutionId, ExecutionStatus, HarnessKind, ProjectId, RequestId, StepId,
    StepState, TaskId,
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
}

impl EventPayload for GlobalEvent {
    const SCHEMA_VERSION: u32 = 1;
}

/// Project journal: tasks and chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProjectEvent {
    TaskCreated {
        task: TaskId,
        title: String,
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
    },
    TaskUpdated {
        task: TaskId,
        title: Option<String>,
        description: Option<String>,
        success_criteria: Option<Vec<String>>,
    },
    ExecutionCreated {
        task: TaskId,
        execution: ExecutionId,
        orchestration: String,
    },
    ChatCreated {
        chat: ChatId,
        harness: HarnessKind,
        model: Option<String>,
    },
    TaskDeleted {
        task: TaskId,
    },
    /// "B waits for A" (§8): `task` cannot start before `depends_on` is done.
    TaskDependencyAdded {
        task: TaskId,
        depends_on: TaskId,
    },
    TaskDependencyRemoved {
        task: TaskId,
        depends_on: TaskId,
    },
    /// Priority order of the To-do column (§8, drag and drop): `order` lists tasks from
    /// the most to the least urgent. Tasks it leaves out keep their creation order, after.
    TodoReordered {
        order: Vec<TaskId>,
    },
    /// Launch `task` at `at` (§8, "lancement programmé").
    LaunchScheduled {
        task: TaskId,
        at: Timestamp,
        orchestration: String,
        mode: WorkMode,
        /// Selected repositories; `None` = every repository of the project.
        #[serde(default)]
        repos: Option<Vec<String>>,
    },
    /// The scheduled launch of `task` is withdrawn (started, or cancelled by the human).
    LaunchUnscheduled {
        task: TaskId,
        #[serde(default)]
        reason: Option<String>,
    },
}

impl EventPayload for ProjectEvent {
    const SCHEMA_VERSION: u32 = 1;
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
    /// Where the agents work, written once the workspace is prepared (§8).
    WorkspacePrepared {
        mode: WorkMode,
        repos: Vec<WorkspaceRepo>,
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

impl EventPayload for ExecutionEvent {
    const SCHEMA_VERSION: u32 = 1;
}

/// Answer to a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    AllowOnce,
    AllowAlways,
    Deny,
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
            Self::Question | Self::AskHuman | Self::LoopMax | Self::StepFailure => {
                ExecutionStatus::WaitingAnswer
            }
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
            v: ProjectEvent::SCHEMA_VERSION,
            seq: 1,
            ts: Timestamp::UNIX_EPOCH,
            event: ProjectEvent::TaskCreated {
                task: TaskId::from("t1"),
                title: "Add login".into(),
                description: String::new(),
                success_criteria: vec!["Tests pass".into()],
                ticket_url: None,
                external_content: false,
            },
        };
        let line = serde_json::to_string(&env).unwrap();
        assert!(line.contains(r#""type":"task_created""#));
        let back: EventEnvelope<ProjectEvent> = serde_json::from_str(&line).unwrap();
        assert_eq!(back, env);
    }
}
