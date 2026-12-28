//! The JSON shapes the service answers with.

use super::*;
use honeypot_core::{
    EventEnvelope, ExecutionEvent, ExecutionId, ExecutionStatus, ProjectId, RequestId, StepId,
    StepState, TaskId,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize)]
pub struct ApiRepo {
    pub name: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiProject {
    pub id: ProjectId,
    /// Human name (`project.yaml`); `None` when the project left the root folder.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub home_dir: Option<String>,
    #[serde(default)]
    pub added: bool,
    #[serde(default)]
    pub repos: Vec<ApiRepo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiExecutionSummary {
    #[serde(default)]
    pub id: Option<ExecutionId>,
    #[serde(default)]
    pub orchestration: String,
    #[serde(default)]
    pub status: Option<ExecutionStatus>,
    #[serde(default)]
    pub created_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiTask {
    pub id: TaskId,
    /// [`NO_PROJECT`] when the task has none.
    #[serde(default = "no_project", deserialize_with = "project_or_none")]
    pub project: ProjectId,
    /// Human name of the project; `None` for an older service or a project gone from the root.
    #[serde(default)]
    pub project_name: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default)]
    pub ticket_url: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<TaskId>,
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub latest_execution: Option<ExecutionId>,
    #[serde(default)]
    pub status: Option<ExecutionStatus>,
    #[serde(default)]
    pub executions: Option<Vec<ApiExecutionSummary>>,
    /// A launch planned at a given time.
    #[serde(default)]
    pub scheduled: Option<ApiScheduled>,
    /// When the task was closed; `None` while it is open.
    #[serde(default)]
    pub closed_at: Option<Timestamp>,
}

/// Stands for the project of a task that has none, as in the links (`task:-/<task>`).
pub const NO_PROJECT: &str = "-";

fn no_project() -> ProjectId {
    ProjectId::from(NO_PROJECT)
}

fn project_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ProjectId, D::Error> {
    Ok(Option::<ProjectId>::deserialize(d)?.unwrap_or_else(no_project))
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiScheduled {
    pub at: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiColumn {
    #[serde(default)]
    pub tasks: Vec<ApiTask>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiKanban {
    #[serde(default)]
    pub activity: Option<Vec<ApiExecution>>,
    #[serde(default)]
    pub columns: Vec<ApiColumn>,
    /// Closed tasks, only asked with `?include_closed=true`.
    #[serde(default)]
    pub closed: Vec<ApiTask>,
}

/// Answer of `POST /projects/{p}/tasks/{t}/close`.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiCloseReport {
    #[serde(default)]
    pub resources: Vec<ReleasedLine>,
}

pub fn closed_task(task: &ApiTask) -> ClosedTask {
    ClosedTask {
        id: task.id.clone(),
        project: task.project.clone(),
        title: task.title.clone(),
        closed_at: task.closed_at,
    }
}

impl ApiKanban {
    /// Every task, column after column (the service orders each column by creation).
    pub fn tasks(self) -> Vec<ApiTask> {
        self.columns.into_iter().flat_map(|c| c.tasks).collect()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiStep {
    pub state: StepState,
    #[serde(default)]
    pub reason: Option<String>,
    /// When its current run started (journal time).
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    /// When it ended.
    #[serde(default)]
    pub ended_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiPending {
    pub request: RequestId,
    pub step: StepId,
    /// `review`, `question`, `ask_human`, `loop_max`, `step_failure` or `permission`.
    pub kind: String,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    /// Files a gate shows and nobody wrote (older services: never said).
    #[serde(default)]
    pub missing: Vec<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub input: Option<Value>,
    /// A review that ends its run (older services: never said).
    #[serde(default)]
    pub last_step: bool,
    /// What the reviewer agent said, for a review (older services: never said).
    #[serde(default)]
    pub verdict: Option<Value>,
    pub requested_at: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiArtifact {
    pub step: StepId,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiCheckpoint {
    pub step: StepId,
    pub repo: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiExecution {
    pub id: ExecutionId,
    pub task: TaskId,
    #[serde(default)]
    pub orchestration: String,
    pub status: ExecutionStatus,
    /// Why it failed, was interrupted or paused.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub steps: BTreeMap<StepId, ApiStep>,
    #[serde(default)]
    pub pending: Vec<ApiPending>,
    #[serde(default)]
    pub artifacts: Vec<ApiArtifact>,
    #[serde(default)]
    pub checkpoints: Vec<ApiCheckpoint>,
    /// Where the agents work; `None` for journals written before it was recorded.
    #[serde(default)]
    pub workspace: Option<ApiWorkspace>,
    /// Agents of each step (journal step id), with their harness and model.
    #[serde(default)]
    pub step_agents: BTreeMap<String, Vec<ApiStepAgent>>,
    /// Agents of the execution waiting for a slot.
    #[serde(default)]
    pub queue: Vec<ApiQueued>,
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    #[serde(default)]
    pub updated_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiWorkspace {
    /// `worktree` or `current_branch`.
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub repos: Vec<ApiWorkspaceRepo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiWorkspaceRepo {
    pub name: String,
    #[serde(default)]
    pub branch: Option<String>,
    /// Directory the agents work in (the repository or its worktree).
    #[serde(default)]
    pub workdir: String,
}

/// One agent of `step_agents`.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiStepAgent {
    pub name: String,
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    /// `step`, `supervisor` or `sub_agent`.
    #[serde(default)]
    pub role: String,
}

/// One agent of `queue`.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiQueued {
    #[serde(default)]
    pub step: Option<StepId>,
    #[serde(default)]
    pub quota: String,
    /// `quota_paused`, `project_limit`, `harness_limit`, `total_limit` or `ready`.
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// An agent of `GET /executions/{e}/agents` (one cockpit lane).
#[derive(Debug, Clone, Deserialize)]
pub struct ApiAgent {
    pub name: String,
    /// `queued`, `running`, `succeeded` or `failed`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub harness: Option<String>,
    /// Time of its latest journal event (message, tool call, output…).
    #[serde(default)]
    pub last_activity_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiAgents {
    #[serde(default)]
    pub agents: Vec<ApiAgent>,
}

/// One harness of `GET /harnesses`.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiHarnessUsage {
    pub quota: String,
    #[serde(default)]
    pub running: u32,
    #[serde(default)]
    pub queued: u32,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiHarnesses {
    #[serde(default)]
    pub harnesses: Vec<ApiHarnessUsage>,
}

impl ApiExecution {
    /// An ended execution never changes again (it can be memoized).
    pub fn is_final(&self) -> bool {
        is_final(self.status)
    }
}

pub fn is_final(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Succeeded
            | ExecutionStatus::Failed
            | ExecutionStatus::Cancelled
            | ExecutionStatus::Interrupted
    )
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiInboxItem {
    #[serde(flatten)]
    pub pending: ApiPending,
    pub execution: ExecutionId,
    pub project: ProjectId,
    pub task: TaskId,
    #[serde(default)]
    pub task_title: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
    /// The decision waits longer than the human-wait threshold (older services: never).
    #[serde(default)]
    pub overdue: bool,
    /// The concierge looks at it until then.
    #[serde(default)]
    pub concierge_until: Option<Timestamp>,
    /// A review of a task that changed no file (older services: never said).
    #[serde(default)]
    pub unchanged: bool,
    /// A review held while an agent works again (older services: never).
    #[serde(default)]
    pub agent_at_work: bool,
}

/// A stall alert (`alerts` of `GET /inbox`, spec §17).
#[derive(Debug, Clone, Deserialize)]
pub struct ApiAlert {
    pub id: String,
    /// `no_progress`, `goes_in_circles`…; those not known here are ignored (newer service).
    pub rule: String,
    pub execution: ExecutionId,
    pub project: ProjectId,
    pub task: TaskId,
    #[serde(default)]
    pub task_title: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
    #[serde(default)]
    pub step: Option<StepId>,
    #[serde(default)]
    pub agent: Option<String>,
    pub since: Timestamp,
    #[serde(default)]
    pub details: ApiAlertDetails,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApiAlertDetails {
    #[serde(default)]
    pub minutes: Option<u32>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub count: Option<u32>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub iteration: Option<u32>,
    #[serde(default)]
    pub max_iterations: Option<u32>,
    #[serde(default)]
    pub cause: Option<String>,
    #[serde(default)]
    pub attempts: Vec<honeypot_core::StallAttempt>,
    #[serde(default)]
    pub subject: Option<String>,
}

/// A task proposed by an agent (`proposals` of `GET /inbox`).
#[derive(Debug, Clone, Deserialize)]
pub struct ApiProposalItem {
    pub id: String,
    pub project: ProjectId,
    pub execution: ExecutionId,
    #[serde(default)]
    pub task: Option<TaskId>,
    #[serde(default)]
    pub task_title: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
    pub proposal: ApiProposal,
    pub proposed_at: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiProposal {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default)]
    pub proposed_by: String,
    pub step: StepId,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiInbox {
    #[serde(default)]
    pub items: Vec<ApiInboxItem>,
    #[serde(default)]
    pub proposals: Vec<ApiProposalItem>,
    #[serde(default)]
    pub alerts: Vec<ApiAlert>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiCatalogEntry {
    pub name: String,
    /// `root` or `project`.
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub definition: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiDiagnostic {
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiDiagnostics {
    #[serde(default)]
    pub diagnostics: Vec<ApiDiagnostic>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiEvents {
    #[serde(default)]
    pub events: Vec<EventEnvelope<ExecutionEvent>>,
}
