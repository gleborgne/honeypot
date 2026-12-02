//! Workstreams (§8, "Chantiers dans d'autres projets"): the engine side.
//!
//! A supervisor delegates a child task to another project (`delegate_task`), follows it
//! (`task_status`, `wait_task`), talks to it (`message_task`) and answers the questions
//! of its agents (`answer_question`, `escalate_question`). Agents of a workstream send
//! notes (`report_progress`) and questions (`ask_parent`) to the parent.
//!
//! The engine runs executions of one project at a time and knows nothing of the other
//! projects, the task journals or the human's inbox: the host (the local service)
//! implements [`WorkstreamHost`] and is injected with [`crate::Engine::set_workstream_host`].
//! The engine checks what it knows (the caller's role, whether the calling task is itself
//! a workstream) and leaves the rest (allowed projects, limits, keys, approval) to the host.

use std::path::PathBuf;

use async_trait::async_trait;
use honeypot_core::{
    ExecutionId, ExecutionStatus, ProjectId, RequestId, StateFamily, TaskId, WorkstreamEnd,
    WorkstreamStart,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::tools::ToolError;

/// The supervisor run that calls a workstream tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentRef {
    pub project: ProjectId,
    pub task: TaskId,
    pub execution: ExecutionId,
    /// Agent definition name of the supervisor (`lead`).
    pub agent: String,
}

/// The agent run of a workstream execution that calls a workstream tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildRef {
    pub project: ProjectId,
    pub task: TaskId,
    pub execution: ExecutionId,
    /// Agent definition name (`dev`).
    pub agent: String,
}

/// A repository of the parent workspace, handed to the workstream read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentRepo {
    pub name: String,
    pub workdir: PathBuf,
    #[serde(default)]
    pub branch: Option<String>,
}

/// An artifact of the parent execution given to the workstream (`inputs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentInput {
    pub name: String,
    /// The file in the parent execution's artifacts, copied at launch.
    pub path: PathBuf,
}

/// `delegate_task` once the engine checked the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegateRequest {
    pub parent: ParentRef,
    /// Title of the parent task (for the generated context).
    pub parent_title: String,
    pub parent_repos: Vec<ParentRepo>,
    /// Target project (folder name).
    pub project: ProjectId,
    /// Idempotence key, unique per parent task.
    pub key: String,
    pub title: String,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub orchestration: Option<String>,
    pub start: WorkstreamStart,
    pub inputs: Vec<ParentInput>,
    /// Ask for a new run of a finished workstream with the same key.
    pub relaunch: bool,
}

/// What `delegate_task` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegateAction {
    /// A new workstream was created.
    Created,
    /// The key exists and its workstream runs: the new description was sent to it.
    MessageSent,
    /// The key exists and its workstream is finished: nothing done (use `relaunch`).
    Existing,
    /// A new run of the existing workstream was requested.
    Relaunched,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegateOutcome {
    pub action: DelegateAction,
    pub project: ProjectId,
    pub task: TaskId,
    /// The execution started at once (auto-launch), if any.
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    /// The launch waits for the human's approval.
    pub pending_approval: bool,
    /// Launched once the parent's own run succeeds.
    pub start: WorkstreamStart,
}

/// A question of a workstream agent (`ask_parent`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionView {
    pub id: RequestId,
    /// Agent definition name of the asking agent.
    pub agent: String,
    pub question: String,
    pub asked_at: Timestamp,
    /// Handed to the human (by the supervisor, a timeout, or no supervisor running).
    pub escalated: bool,
    #[serde(default)]
    pub answer: Option<String>,
    /// Supervisor agent name; `None` with an answer = the human.
    #[serde(default)]
    pub answered_by: Option<String>,
}

/// A progress note (`report_progress`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressView {
    pub agent: String,
    pub note: String,
    pub at: Timestamp,
}

/// Where a workstream stands, as the parent sees it (`task_status`, `wait_task`, API).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkstreamSummary {
    pub project: ProjectId,
    pub task: TaskId,
    #[serde(default)]
    pub key: Option<String>,
    pub title: String,
    pub start: WorkstreamStart,
    /// `false` when the workstream's project is no longer known (removed).
    pub available: bool,
    pub family: StateFamily,
    /// Status of the latest execution, if any.
    #[serde(default)]
    pub status: Option<ExecutionStatus>,
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    /// Final state; `None` while the workstream may still change.
    #[serde(default)]
    pub end: Option<WorkstreamEnd>,
    /// The task was closed (a final state too).
    pub closed: bool,
    pub launch_pending: bool,
    pub steps_done: usize,
    pub steps_total: usize,
    #[serde(default)]
    pub current_step: Option<String>,
    #[serde(default)]
    pub last_activity: Option<Timestamp>,
    /// Decisions waiting for the human (questions, reviews, permissions, launch).
    pub pending_decisions: usize,
    pub pull_requests: Vec<String>,
    /// `summary.md` of the latest execution, when written.
    #[serde(default)]
    pub summary_path: Option<PathBuf>,
    /// Declared output artifacts of the latest execution that exist.
    pub outputs: Vec<PathBuf>,
    #[serde(default)]
    pub last_progress: Option<ProgressView>,
    /// Questions of its agents still waiting for the parent supervisor or the human.
    pub questions: Vec<QuestionView>,
}

impl WorkstreamSummary {
    /// Done, failed, cancelled, refused or closed: `wait_task` returns.
    pub fn is_final(&self) -> bool {
        self.end.is_some() || self.closed || !self.available
    }

    /// A question waits for the parent supervisor.
    pub fn has_question_for_supervisor(&self) -> bool {
        self.questions
            .iter()
            .any(|q| q.answer.is_none() && !q.escalated)
    }
}

/// What the engine asks of the host. Every method answers a tool call; refusals are
/// [`ToolError`]s with an English, developer-facing message for the agent.
#[async_trait]
pub trait WorkstreamHost: Send + Sync {
    /// `delegate_task`: allowed projects, the per-task limit, idempotence by key,
    /// approval or auto-launch.
    async fn delegate(&self, request: DelegateRequest) -> Result<DelegateOutcome, ToolError>;

    /// Summaries of the workstreams of `parent`'s task; `target` (a key or a task id)
    /// narrows to one.
    async fn status(
        &self,
        parent: &ParentRef,
        target: Option<&str>,
    ) -> Result<Vec<WorkstreamSummary>, ToolError>;

    /// A counter bumped at every workstream change: `wait_task` sleeps on it.
    fn changes(&self) -> watch::Receiver<u64>;

    /// `message_task`: delivers `text` to the agents of the workstream's running execution.
    async fn message(&self, parent: &ParentRef, target: &str, text: &str) -> Result<(), ToolError>;

    /// `report_progress`.
    async fn report_progress(&self, child: &ChildRef, note: &str) -> Result<(), ToolError>;

    /// `answer_question`: the first answer wins.
    async fn answer_question(
        &self,
        parent: &ParentRef,
        question: &RequestId,
        answer: &str,
    ) -> Result<(), ToolError>;

    /// `escalate_question`: the question goes to the human.
    async fn escalate_question(
        &self,
        parent: &ParentRef,
        question: &RequestId,
        note: Option<&str>,
    ) -> Result<(), ToolError>;
}
