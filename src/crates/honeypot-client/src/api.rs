//! The JSON of the service API (`honeypot-service/API.md`) and its mapping onto the screen DTOs.
//!
//! Pure functions only (no I/O), so the mapping is tested without a network. Unknown or missing
//! fields fall back to defaults: a newer service must not break the app.

use std::collections::BTreeMap;

use honeypot_core::{
    ChatId, EventEnvelope, ExecutionEvent, ExecutionId, ExecutionStatus, HumanRequestKind,
    ProjectId, RequestId, StepId, StepState, TaskId,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use honeypot_i18n::trf;

// ---------------------------------------------------------------- API shapes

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
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub input: Option<Value>,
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
}

/// A stall alert (`alerts` of `GET /inbox`, spec §17).
#[derive(Debug, Clone, Deserialize)]
pub struct ApiAlert {
    pub id: String,
    /// `no_progress`, `repeated_error`, `loop_near_max`; others are ignored (newer service).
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
    pub count: Option<u32>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub iteration: Option<u32>,
    #[serde(default)]
    pub max_iterations: Option<u32>,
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

#[derive(Debug, Clone, Deserialize)]
struct ApiErrorBody {
    error: ApiErrorDetail,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiErrorDetail {
    code: String,
    #[serde(default)]
    message: String,
}

// ---------------------------------------------------------------- errors

/// Error of a non-2xx answer: `{"error": {"code", "message"}}`, 401 without a body.
pub fn error_from(status: u16, body: &str) -> ClientError {
    if status == 401 {
        return ClientError::Unauthorized;
    }
    match serde_json::from_str::<ApiErrorBody>(body) {
        Ok(parsed) => ClientError::Api {
            code: parsed.error.code,
            message: parsed.error.message,
        },
        Err(_) => ClientError::BadResponse(format!("HTTP {status}")),
    }
}

// ---------------------------------------------------------------- time

/// Whole minutes from `from` to `to` (0 when negative).
pub fn minutes_between(from: Timestamp, to: Timestamp) -> u32 {
    u32::try_from(to.duration_since(from).as_mins().max(0)).unwrap_or(u32::MAX)
}

/// `HH:MM` in the system time zone.
pub fn clock(ts: Timestamp) -> String {
    ts.to_zoned_datetime(TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

// ---------------------------------------------------------------- orchestrations

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn step_kind(step_type: &str) -> StepKind {
    match step_type {
        "supervised" => StepKind::Supervised,
        "human_gate" => StepKind::HumanGate,
        "action" => StepKind::Action,
        "loop" => StepKind::Loop,
        // `agent`, and a sub-orchestration (agents again, one level down).
        _ => StepKind::Agent,
    }
}

/// Technical detail of a step of an orchestration definition (agent, supervisor, gate kind...).
pub fn step_detail(step: &Value) -> String {
    let step_type = str_field(step, "type").unwrap_or_default();
    let field = match step_type {
        "agent" => "agent",
        "supervised" => "supervisor",
        "human_gate" => "kind",
        "action" => "action",
        "orchestration" => "use",
        _ => "",
    };
    let main = str_field(step, field).unwrap_or_default().to_owned();
    match step.get("allowed_agents").and_then(Value::as_array) {
        Some(agents) if !agents.is_empty() => {
            let names: Vec<&str> = agents.iter().filter_map(Value::as_str).collect();
            format!("{main} → {}", names.join(", "))
        }
        _ => main,
    }
}

/// The top-level steps of an orchestration definition (the `definition` of the catalog).
pub fn orch_steps(definition: &Value) -> Vec<OrchStep> {
    definition
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .map(|s| OrchStep {
                    id: str_field(s, "id").unwrap_or_default().to_owned(),
                    kind: step_kind(str_field(s, "type").unwrap_or_default()),
                    detail: step_detail(s),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn orchestration_summary(
    entry: &ApiCatalogEntry,
    yaml: Option<String>,
    valid: bool,
) -> OrchestrationSummary {
    OrchestrationSummary {
        id: entry.name.clone(),
        scope: scope(&entry.scope),
        file: entry.path.clone(),
        description: str_field(&entry.definition, "description")
            .unwrap_or_default()
            .to_owned(),
        steps: orch_steps(&entry.definition),
        // The service gives the parsed definition; the raw file is read when it is reachable.
        yaml: yaml
            .unwrap_or_else(|| serde_json::to_string_pretty(&entry.definition).unwrap_or_default()),
        valid,
    }
}

fn scope(raw: &str) -> Scope {
    if raw == "project" {
        Scope::Project
    } else {
        Scope::Global
    }
}

// ---------------------------------------------------------------- executions

/// Steps of an execution in the order of its orchestration. Steps the definition does not list
/// (it changed since the start) are appended; nested steps (`parent.child`) are left out.
pub fn step_views(exec: &ApiExecution, definition: Option<&Value>) -> Vec<StepView> {
    let mut views: Vec<StepView> = Vec::new();
    let defined = definition.map(orch_steps).unwrap_or_default();
    for step in &defined {
        let record = exec.steps.get(&StepId::from(step.id.as_str()));
        views.push(StepView {
            id: StepId::from(step.id.as_str()),
            kind: step.kind,
            state: record.map_or(StepState::Queued, |r| r.state),
            detail: detail_with_reason(&step.detail, record),
            started_at: record.and_then(|r| r.started_at),
            ended_at: record.and_then(|r| r.ended_at),
        });
    }
    for (id, record) in &exec.steps {
        if id.as_str().contains('.') || views.iter().any(|v| &v.id == id) {
            continue;
        }
        views.push(StepView {
            id: id.clone(),
            kind: StepKind::Agent,
            state: record.state,
            detail: detail_with_reason("", Some(record)),
            started_at: record.started_at,
            ended_at: record.ended_at,
        });
    }
    views
}

fn detail_with_reason(detail: &str, record: Option<&ApiStep>) -> String {
    match record.and_then(|r| r.reason.as_deref()) {
        Some(reason) if !reason.is_empty() && detail.is_empty() => reason.to_owned(),
        Some(reason) if !reason.is_empty() => format!("{detail} · {reason}"),
        _ => detail.to_owned(),
    }
}

/// Index of the step to show as current: running or waiting, else the first queued one.
pub fn current_step(steps: &[StepView]) -> usize {
    steps
        .iter()
        .position(|s| {
            matches!(
                s.state,
                StepState::Running | StepState::WaitingHuman | StepState::Failed
            )
        })
        .or_else(|| steps.iter().position(|s| s.state == StepState::Queued))
        .unwrap_or(steps.len().saturating_sub(1))
}

fn duration_minutes(exec: &ApiExecution, now: Timestamp) -> u32 {
    let Some(start) = exec.started_at else {
        return 0;
    };
    let end = if exec.is_final() {
        exec.updated_at.unwrap_or(now)
    } else {
        now
    };
    minutes_between(start, end)
}

pub fn execution_view(
    exec: &ApiExecution,
    definition: Option<&Value>,
    now: Timestamp,
) -> ExecutionView {
    let steps = step_views(exec, definition);
    let current = current_step(&steps);
    let mut artifacts: Vec<ArtifactRef> = exec
        .artifacts
        .iter()
        .map(|a| ArtifactRef {
            name: a.name.clone(),
            produced_by: if a.name == "task.md" {
                Producer::You
            } else {
                Producer::Agent(a.step.to_string())
            },
        })
        .collect();
    // Computed on demand by the service, always readable.
    artifacts.push(ArtifactRef {
        name: "execution.diff".into(),
        produced_by: Producer::Engine,
    });
    let (mode, branch, repos) = workspace(exec);
    ExecutionView {
        id: exec.id.clone(),
        task: exec.task.clone(),
        orchestration: exec.orchestration.clone(),
        status: exec.status,
        mode,
        branch,
        repos,
        minutes: duration_minutes(exec, now),
        steps,
        current_step: current,
        lanes: Vec::new(),
        checkpoints: checkpoints(exec, now),
        artifacts,
        next_decision: None,
        diff_stats: DiffStats::default(),
        reason: exec.reason.clone().filter(|r| !r.is_empty()),
        workdirs: exec
            .workspace
            .iter()
            .flat_map(|w| {
                w.repos
                    .iter()
                    .map(|r| r.workdir.clone())
                    .filter(|d| !d.is_empty())
            })
            .collect(),
        status_minutes: status_since(exec).map(|at| minutes_between(at, now)),
        step_agents: exec
            .step_agents
            .iter()
            .map(|(step, agents)| (step.clone(), agents.iter().map(step_agent).collect()))
            .collect(),
        queue: exec.queue.iter().map(queued_step).collect(),
    }
}

/// When the execution entered its status: the oldest pending request while it waits for the
/// human, else its last change.
fn status_since(exec: &ApiExecution) -> Option<Timestamp> {
    let waiting = matches!(
        exec.status,
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    );
    let asked = exec.pending.iter().map(|p| p.requested_at).min();
    match (waiting, asked) {
        (true, Some(at)) => Some(at),
        _ => exec.updated_at.or(exec.started_at),
    }
}

pub fn step_agent(agent: &ApiStepAgent) -> StepAgent {
    StepAgent {
        name: agent.name.clone(),
        harness: agent.harness.clone(),
        model: agent.model.clone().filter(|m| !m.is_empty()),
        role: match agent.role.as_str() {
            "supervisor" => AgentRole::Supervisor,
            "sub_agent" => AgentRole::SubAgent,
            _ => AgentRole::Step,
        },
    }
}

pub fn queued_step(queued: &ApiQueued) -> QueuedStep {
    let limit = queued.limit.unwrap_or_default();
    QueuedStep {
        step: queued.step.clone(),
        quota: queued.quota.clone(),
        reason: match queued.reason.as_str() {
            "quota_paused" => QueueReason::QuotaPaused,
            "task_limit" => QueueReason::TaskLimit(limit),
            "project_limit" => QueueReason::ProjectLimit(limit),
            "harness_limit" => QueueReason::HarnessLimit(limit),
            "total_limit" => QueueReason::TotalLimit(limit),
            _ => QueueReason::Ready,
        },
    }
}

pub fn quota_state(usage: &ApiHarnessUsage) -> QuotaState {
    QuotaState {
        quota: usage.quota.clone(),
        paused: usage.paused,
        running: usage.running,
        queued: usage.queued,
        limit: usage.limit,
    }
}

/// Description, criteria, ticket and history of a task (`GET /projects/{p}/tasks/{t}`).
pub fn task_info(task: &ApiTask, now: Timestamp) -> TaskInfo {
    let mut executions: Vec<(Option<Timestamp>, ExecutionSummary)> = task
        .executions
        .iter()
        .flatten()
        .filter_map(|e| {
            let id = e.id.clone()?;
            Some((
                e.created_at,
                ExecutionSummary {
                    id,
                    orchestration: e.orchestration.clone(),
                    status: e.status,
                    minutes_ago: e.created_at.map_or(0, |at| minutes_between(at, now)),
                },
            ))
        })
        .collect();
    executions.sort_by_key(|e| std::cmp::Reverse(e.0));
    TaskInfo {
        description: task.description.clone(),
        criteria: task.success_criteria.clone(),
        ticket: task.ticket_url.clone().filter(|t| !t.trim().is_empty()),
        executions: executions.into_iter().map(|(_, e)| e).collect(),
    }
}

/// Work mode, branch and repositories of an execution. Older journals have no workspace: the
/// repositories then come from the checkpoints.
fn workspace(exec: &ApiExecution) -> (WorkMode, Option<String>, Vec<String>) {
    if let Some(ws) = &exec.workspace {
        let mode = if ws.mode == "current_branch" {
            WorkMode::CurrentBranch
        } else {
            WorkMode::Worktree
        };
        let mut branches: Vec<String> = Vec::new();
        for branch in ws.repos.iter().filter_map(|r| r.branch.clone()) {
            if !branches.contains(&branch) {
                branches.push(branch);
            }
        }
        let repos = ws.repos.iter().map(|r| r.name.clone()).collect();
        let branch = (!branches.is_empty()).then(|| branches.join(", "));
        return (mode, branch, repos);
    }
    let mut repos: Vec<String> = Vec::new();
    for c in &exec.checkpoints {
        if !repos.contains(&c.repo) {
            repos.push(c.repo.clone());
        }
    }
    (WorkMode::Worktree, None, repos)
}

/// One checkpoint per step, newest first: the service takes one per repository before each
/// step that can write. Its id is the step to go back before (`POST .../rewind`).
pub fn checkpoints(exec: &ApiExecution, now: Timestamp) -> Vec<Checkpoint> {
    let mut latest: Vec<&ApiCheckpoint> = Vec::new();
    for c in &exec.checkpoints {
        match latest.iter_mut().find(|l| l.step == c.step) {
            Some(slot) if slot.created_at < c.created_at => *slot = c,
            Some(_) => {}
            None => latest.push(c),
        }
    }
    latest.sort_by_key(|c| std::cmp::Reverse(c.created_at));
    latest
        .into_iter()
        .map(|c| Checkpoint {
            id: c.step.to_string(),
            label: CheckpointLabel::BeforeStep(c.step.clone()),
            minutes_ago: minutes_between(c.created_at, now),
        })
        .collect()
}

// ---------------------------------------------------------------- lanes

/// Tool calls of each agent, from the journal (the colored blocks of its lane).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentActivity {
    /// Kind of each tool call, oldest first, per agent name.
    pub calls: BTreeMap<String, Vec<BlockKind>>,
}

impl AgentActivity {
    /// Counts one journal event.
    pub fn record(&mut self, event: &ExecutionEvent) {
        if let ExecutionEvent::ToolCall { agent, tool, .. } = event {
            let kind = match tool_kind(tool) {
                LogKind::Write => BlockKind::Write,
                LogKind::Command => BlockKind::Command,
                LogKind::Mcp => BlockKind::Mcp,
                _ => BlockKind::Read,
            };
            self.calls.entry(agent.clone()).or_default().push(kind);
        }
    }
}

/// Most blocks shown in one lane: the latest calls.
const LANE_BLOCKS: usize = 12;

/// Consecutive calls of the same kind as one block, wider with more calls.
fn blocks(calls: &[BlockKind]) -> Vec<(BlockKind, u8)> {
    let mut out: Vec<(BlockKind, u8)> = Vec::new();
    for kind in calls {
        match out.last_mut() {
            Some((last, width)) if last == kind => *width = width.saturating_add(1),
            _ => out.push((*kind, 1)),
        }
    }
    let skip = out.len().saturating_sub(LANE_BLOCKS);
    out.split_off(skip)
}

/// The cockpit lanes: one per agent of the execution. `waiting` names the agents that wait for
/// the human (a permission asked).
pub fn lanes(agents: &[ApiAgent], activity: &AgentActivity, waiting: &[String]) -> Vec<LaneView> {
    agents
        .iter()
        .map(|agent| {
            let calls = activity
                .calls
                .get(&agent.name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let harness = agent.harness.clone().unwrap_or_default();
            let status = match agent.status.as_str() {
                "succeeded" | "failed" => LaneStatus::Finished,
                // Waiting for a slot of its harness.
                "queued" => LaneStatus::WaitingFor(harness.clone()),
                "asleep" => LaneStatus::WaitingFor(honeypot_i18n::tr("ui.lane.its_agents")),
                _ if waiting.contains(&agent.name) => {
                    LaneStatus::WaitingFor(honeypot_i18n::tr("ui.lane.you"))
                }
                _ => match calls.last() {
                    Some(BlockKind::Write) => LaneStatus::Writing,
                    Some(BlockKind::Command) => LaneStatus::RunningTests,
                    _ => LaneStatus::Reading,
                },
            };
            LaneView {
                name: agent.name.clone(),
                harness,
                blocks: blocks(calls),
                status,
                last_activity: agent.last_activity_at,
            }
        })
        .collect()
}

// ---------------------------------------------------------------- kanban cards

fn pending_badge(kind: &str) -> Badge {
    match kind {
        "permission" => Badge::PermissionAsked,
        "review" => Badge::InReviewStep,
        "step_failure" | "loop_max" => Badge::StepFailed,
        _ => Badge::Question,
    }
}

/// One kanban card. `exec` is the latest execution of the task (when it has one), `definition`
/// its orchestration, `all` every task (to name the dependency).
pub fn task_card(
    task: &ApiTask,
    exec: Option<&ApiExecution>,
    definition: Option<&Value>,
    all: &[ApiTask],
    now: Timestamp,
) -> TaskCard {
    let mut badges = Vec::new();
    if task.blocked {
        let open = task
            .depends_on
            .iter()
            .filter(|d| {
                all.iter()
                    .find(|t| &t.id == *d)
                    .is_none_or(|t| t.status != Some(ExecutionStatus::Succeeded))
            })
            .count();
        badges.push(Badge::BlockedBy(open.max(1)));
    }
    let steps = exec.map(|e| step_views(e, definition)).unwrap_or_default();
    if let Some(exec) = exec {
        for pending in &exec.pending {
            let badge = pending_badge(&pending.kind);
            if !badges.contains(&badge) {
                badges.push(badge);
            }
        }
    }
    if let Some(plan) = &task.scheduled {
        badges.push(Badge::Scheduled(plan.at));
    }
    let status = exec.map(|e| e.status).or(task.status);
    let mut activity = exec.map(|e| task_activity(e, &steps)).unwrap_or_default();
    if activity.execution.is_none() {
        activity.execution = task.latest_execution.clone();
    }
    TaskCard {
        id: task.id.clone(),
        project: task.project.clone(),
        project_name: task.project_name.clone().unwrap_or_default(),
        title: task.title.clone(),
        orchestration: exec
            .map(|e| e.orchestration.clone())
            .or_else(|| {
                task.executions
                    .as_ref()
                    .and_then(|list| list.last())
                    .map(|e| e.orchestration.clone())
            })
            .unwrap_or_default(),
        status,
        steps_total: steps.len(),
        steps_done: steps
            .iter()
            .filter(|s| matches!(s.state, StepState::Succeeded | StepState::Skipped))
            .count(),
        human_step: steps.iter().position(|s| {
            s.kind == StepKind::HumanGate
                && matches!(s.state, StepState::Queued | StepState::WaitingHuman)
        }),
        current_step: steps
            .iter()
            .find(|s| matches!(s.state, StepState::Running | StepState::WaitingHuman))
            .map(|s| s.id.to_string()),
        minutes: exec.map(|e| duration_minutes(e, now)),
        badges,
        ticket: task.ticket_url.clone(),
        depends_on: task.depends_on.clone(),
        depends_on_title: task
            .depends_on
            .first()
            .and_then(|d| all.iter().find(|t| &t.id == d))
            .map(|t| t.title.clone()),
        activity,
    }
}

/// Times and reasons of an execution for the Board. `steps` are its step views.
fn task_activity(exec: &ApiExecution, steps: &[StepView]) -> TaskActivity {
    let current = steps
        .iter()
        .position(|s| {
            matches!(
                s.state,
                StepState::Running | StepState::WaitingHuman | StepState::Failed
            )
        })
        .or_else(|| steps.iter().position(|s| s.state == StepState::Queued));
    let step_running = steps.iter().any(|s| s.state == StepState::Running);
    // A queued execution, or a running one whose agents all wait in the queue, waits for a slot.
    let waits = exec.status == ExecutionStatus::Queued
        || (exec.status == ExecutionStatus::Running && !step_running && !exec.queue.is_empty());
    TaskActivity {
        execution: Some(exec.id.clone()),
        step_number: current.map(|i| i + 1),
        step_started_at: current.and_then(|i| steps[i].started_at),
        last_event_at: exec.updated_at,
        started_at: exec.started_at,
        reason: exec.reason.clone(),
        waiting_slot: waits.then(|| {
            exec.queue
                .first()
                .map(|q| q.quota.clone())
                .unwrap_or_default()
        }),
    }
}

/// Header counters, from the statuses of the tasks' latest executions and the use of each
/// harness (`GET /harnesses`; `None` for an older service without it).
pub fn counters(tasks: &[ApiTask], harnesses: Option<&ApiHarnesses>) -> Counters {
    let count = |st: ExecutionStatus| tasks.iter().filter(|t| t.status == Some(st)).count();
    Counters {
        running: count(ExecutionStatus::Running),
        queued: count(ExecutionStatus::Queued),
        harnesses: harnesses
            .map(|h| {
                h.harnesses
                    .iter()
                    .map(|u| HarnessUsage {
                        name: u.quota.clone(),
                        used: u.running,
                        // No limit: the slots in use are the total.
                        total: u.limit.unwrap_or(u.running),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// `2026-12-02 09:00` (local time) typed by the user, as an instant. Also takes `09:00` (today)
/// and RFC 3339.
pub fn parse_local_time(text: &str, now: Timestamp) -> ClientResult<Timestamp> {
    let raw = text.trim();
    let bad = || ClientError::BadDate(raw.to_owned());
    if let Ok(ts) = raw.parse::<Timestamp>() {
        return Ok(ts);
    }
    let tz = TimeZone::system();
    let civil = match raw.parse::<jiff::civil::DateTime>() {
        Ok(dt) => dt,
        Err(_) => {
            let time: jiff::civil::Time = raw.parse().map_err(|_| bad())?;
            now.to_zoned_datetime(tz.clone()).date().to_datetime(time)
        }
    };
    civil
        .to_zoned_datetime(tz)
        .map(|z| z.timestamp())
        .map_err(|_| bad())
}

/// Tasks still to do or going on (not succeeded, not cancelled), per project.
pub fn active_tasks(tasks: &[ApiTask], project: &ProjectId) -> usize {
    tasks
        .iter()
        .filter(|t| {
            &t.project == project
                && !matches!(
                    t.status,
                    Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled)
                )
        })
        .count()
}

// ---------------------------------------------------------------- inbox

/// Short text of a tool input: the command, the file, or the compact JSON.
pub fn input_summary(input: Option<&Value>) -> String {
    let Some(input) = input else {
        return String::new();
    };
    for key in ["command", "file_path", "path", "url", "pattern", "query"] {
        if let Some(text) = input.get(key).and_then(Value::as_str) {
            return text.to_owned();
        }
    }
    match input {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn decision(item: &ApiInboxItem, now: Timestamp) -> Decision {
    let p = &item.pending;
    let prompt = p.prompt.clone().unwrap_or_default();
    let body = match p.kind.as_str() {
        "permission" => DecisionBody::Permission {
            agent: p.agent.clone().unwrap_or_default(),
            command: {
                let tool = p.tool.clone().unwrap_or_default();
                let input = input_summary(p.input.as_ref());
                if input.is_empty() {
                    tool
                } else {
                    format!("{tool}: {input}")
                }
            },
            // Claude Code's tools carry a one-line `description` of what the call is for.
            reason: p
                .input
                .as_ref()
                .and_then(|i| i.get("description"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            tool: p.tool.clone().unwrap_or_default(),
            input: p.input.clone().unwrap_or(Value::Null),
        },
        "review" => DecisionBody::DiffReview {
            summary: prompt,
            files: 0,
        },
        "step_failure" | "loop_max" => DecisionBody::StepFailure {
            agent: p.agent.clone(),
            error: prompt,
        },
        _ => DecisionBody::Question {
            text: prompt,
            options: p.options.clone(),
        },
    };
    Decision {
        id: p.request.clone(),
        execution: item.execution.clone(),
        task: item.task.clone(),
        task_title: item.task_title.clone().unwrap_or_default(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: p.step.clone(),
        minutes_ago: minutes_between(p.requested_at, now),
        body,
        overdue: item.overdue,
        concierge_until: item.concierge_until,
    }
}

/// A stall alert as an inbox decision (its id is the alert id). `None` for a rule this client
/// does not know (a newer service): the card would say nothing useful.
pub fn alert_decision(item: &ApiAlert, now: Timestamp) -> Option<Decision> {
    let rule = match item.rule.as_str() {
        "no_progress" => StallRule::NoProgress,
        "repeated_error" => StallRule::RepeatedError,
        "loop_near_max" => StallRule::LoopNearMax,
        _ => return None,
    };
    Some(Decision {
        id: RequestId::from(item.id.as_str()),
        execution: item.execution.clone(),
        task: item.task.clone(),
        task_title: item.task_title.clone().unwrap_or_default(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: item.step.clone().unwrap_or_else(|| StepId::from("")),
        minutes_ago: minutes_between(item.since, now),
        body: DecisionBody::StuckAlert {
            rule,
            agent: item.agent.clone().filter(|a| !a.is_empty()),
            details: StallDetails {
                minutes: item.details.minutes,
                count: item.details.count,
                error: item.details.error.clone(),
                iteration: item.details.iteration,
                max_iterations: item.details.max_iterations,
            },
        },
        overdue: false,
        concierge_until: None,
    })
}

/// A task proposal as an inbox decision (its id is the proposal id).
pub fn proposal_decision(item: &ApiProposalItem, now: Timestamp) -> Decision {
    Decision {
        id: RequestId::from(item.id.as_str()),
        execution: item.execution.clone(),
        task: item.task.clone().unwrap_or_else(|| TaskId::from("")),
        task_title: item.task_title.clone().unwrap_or_default(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: item.proposal.step.clone(),
        minutes_ago: minutes_between(item.proposed_at, now),
        body: DecisionBody::TaskProposal {
            title: item.proposal.title.clone(),
            description: item.proposal.description.clone(),
            criteria: item.proposal.success_criteria.clone(),
            proposed_by: item.proposal.proposed_by.clone(),
        },
        overdue: false,
        concierge_until: None,
    }
}

/// The call that answers a proposal: its path and body. `None` for the other answers.
pub fn proposal_call(id: &RequestId, answer: &Answer) -> Option<(String, Value)> {
    let base = format!("/proposals/{}", id.as_str());
    match answer {
        Answer::AcceptProposal(edits) => Some((
            format!("{base}/accept"),
            json!({
                "title": edits.title,
                "description": edits.description,
                "success_criteria": edits.criteria,
            }),
        )),
        Answer::DismissProposal => Some((format!("{base}/dismiss"), json!({}))),
        _ => None,
    }
}

/// Reads the `verdict` artifact (JSON written by `submit_verdict`). `None` when it cannot be
/// understood: the screen then shows no verdict rather than a made-up one.
pub fn parse_verdict(json: &str) -> Option<VerdictView> {
    let v: Value = serde_json::from_str(json).ok()?;
    let kind = match v.get("verdict")?.as_str()? {
        "approved" => VerdictKind::Approved,
        "changes_requested" => VerdictKind::ChangesRequested,
        _ => return None,
    };
    let agent = v
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let points = v
        .get("points")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let criteria = v
        .get("criteria")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let met = c.get("met").and_then(Value::as_bool)?;
                    Some(CriterionView {
                        text: c.get("criterion")?.as_str()?.to_owned(),
                        proof: if met {
                            Proof::VerifiedBy(agent.clone())
                        } else {
                            Proof::NotMet(agent.clone())
                        },
                        checked: met,
                        comment: c
                            .get("comment")
                            .and_then(Value::as_str)
                            .filter(|t| !t.trim().is_empty())
                            .map(str::to_owned),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(VerdictView {
        kind,
        agent,
        points,
        criteria,
    })
}

/// Name of the most recent `verdict` artifact (`verdict`, or `<scope>/verdict` in a
/// sub-orchestration).
pub fn verdict_artifact(artifacts: &[ApiArtifact]) -> Option<String> {
    artifacts
        .iter()
        .rev()
        .find(|a| a.name == "verdict" || a.name.ends_with("/verdict"))
        .map(|a| a.name.clone())
}

/// JSON body of `POST /inbox/{request}/answer`. `None` for [`Answer::PauseTask`]: nothing is
/// answered, the execution is paused instead (the request waits).
pub fn answer_body(answer: &AnswerRequest) -> Option<Value> {
    let comment = answer.comment.clone().filter(|c| !c.trim().is_empty());
    Some(match &answer.answer {
        Answer::Allow(PermissionScope::Once) => json!({ "decision": "allow_once" }),
        Answer::Allow(PermissionScope::Project) => json!({ "decision": "allow_always_project" }),
        Answer::Allow(PermissionScope::Agent) => json!({ "decision": "allow_always_agent" }),
        Answer::Deny => json!({ "decision": "deny" }),
        Answer::Reply(text) => json!({ "kind": "reply", "text": text }),
        Answer::Approve => json!({ "kind": "approve", "comment": comment }),
        Answer::RequestChanges => {
            json!({ "kind": "reject", "feedback": comment.unwrap_or_default() })
        }
        Answer::Retry => json!({ "kind": "retry" }),
        Answer::Skip => json!({ "kind": "skip" }),
        Answer::Abort => json!({ "kind": "abort" }),
        // Pausing and answering a proposal do not go through this route.
        Answer::PauseTask | Answer::AcceptProposal(_) | Answer::DismissProposal => return None,
    })
}

// ---------------------------------------------------------------- journal -> log

fn tool_kind(tool: &str) -> LogKind {
    let lower = tool.to_ascii_lowercase();
    if lower.starts_with("mcp") {
        LogKind::Mcp
    } else if matches!(lower.as_str(), "bash" | "shell" | "run_check" | "exec") {
        LogKind::Command
    } else if [
        "write",
        "edit",
        "multiedit",
        "notebookedit",
        "write_artifact",
    ]
    .contains(&lower.as_str())
    {
        LogKind::Write
    } else {
        LogKind::Read
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut out: String = line.chars().take(200).collect();
    if line.chars().count() > 200 || text.lines().filter(|l| !l.trim().is_empty()).count() > 1 {
        out.push('…');
    }
    out
}

/// The translation of `{prefix}{value}` (the prefix ends with a dot); the value itself when the
/// catalogue does not know it.
fn label(prefix: &str, value: &str) -> String {
    let key = format!("{prefix}{value}");
    let text = trf(&key, &[]).to_string();
    if text == key { value.to_owned() } else { text }
}

fn snake<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// One log line for a journal event; `None` for events the log does not show.
pub fn log_entry(envelope: &EventEnvelope<ExecutionEvent>) -> Option<LogEntry> {
    let time = clock(envelope.ts);
    let mut step: Option<String> = None;
    let mut who: Option<String> = None;
    let mut fact = LogFact::None;
    let (kind, text) = match &envelope.event {
        ExecutionEvent::ToolCall {
            step: s,
            agent,
            tool,
            input,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            let summary = input_summary(Some(input));
            let kind = tool_kind(tool);
            fact = match kind {
                LogKind::Write if tool != "write_artifact" => LogFact::Wrote(summary.clone()),
                LogKind::Command => LogFact::Ran(summary.clone()),
                _ => LogFact::None,
            };
            let text = if summary.is_empty() {
                tool.clone()
            } else {
                format!("{tool}  {summary}")
            };
            (kind, text)
        }
        ExecutionEvent::ToolResult {
            step: s,
            agent,
            output,
            is_error,
            ..
        } => {
            let output = output_text(output);
            let tests = crate::facts::test_counts(&output);
            if !is_error && tests.is_none() {
                return None;
            }
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = match tests {
                Some((passed, failed)) => LogFact::Tests { passed, failed },
                None => LogFact::Error,
            };
            (LogKind::Command, format!("→ {}", first_line(&output)))
        }
        ExecutionEvent::AgentMessage {
            step: s,
            agent,
            text,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = LogFact::Message;
            (LogKind::Message, first_line(text))
        }
        ExecutionEvent::StepStateChanged {
            step: s,
            state,
            reason,
        } => {
            step = Some(s.to_string());
            fact = match state {
                StepState::Succeeded => LogFact::StepSucceeded,
                StepState::Failed => LogFact::StepFailed,
                _ => LogFact::None,
            };
            let mut text = format!("{s} → {}", label("ui.log.step_state.", &snake(state)));
            if let Some(reason) = reason.as_deref().filter(|r| !r.is_empty()) {
                text.push_str(&format!(" ({reason})"));
            }
            (LogKind::Event, text)
        }
        ExecutionEvent::StatusChanged { status, reason } => {
            let mut text = format!("→ {}", label("cli.exec_status.", &snake(status)));
            if let Some(reason) = reason.as_deref().filter(|r| !r.is_empty()) {
                text.push_str(&format!(" ({reason})"));
            }
            (LogKind::Event, text)
        }
        ExecutionEvent::ArtifactWritten { step: s, name } => {
            step = Some(s.to_string());
            fact = LogFact::Artifact(name.clone());
            (LogKind::Write, format!("{s} · {name}"))
        }
        ExecutionEvent::Checkpoint { step: s, repo, .. } => {
            step = Some(s.to_string());
            fact = LogFact::Checkpoint;
            let text = trf(
                "ui.log.checkpoint",
                &[("step", s.to_string()), ("repo", repo.to_string())],
            );
            (LogKind::Event, text.to_string())
        }
        ExecutionEvent::PermissionRequested {
            step: s,
            agent,
            tool,
            input,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = LogFact::Permission;
            (
                LogKind::Event,
                format!("? {tool}  {}", input_summary(Some(input))),
            )
        }
        ExecutionEvent::HumanRequested {
            step: s,
            kind,
            prompt,
            ..
        } => {
            step = Some(s.to_string());
            fact = match kind {
                HumanRequestKind::Review => LogFact::Review,
                _ => LogFact::Question,
            };
            (LogKind::Event, format!("{s} ? {}", first_line(prompt)))
        }
        ExecutionEvent::HumanAnswered { answer, .. } => {
            fact = LogFact::Answered;
            (LogKind::You, label("ui.log.answer.", &snake_kind(answer)))
        }
        ExecutionEvent::PermissionAnswered { decision, .. } => {
            fact = LogFact::Answered;
            (LogKind::You, label("ui.log.decision.", &snake(decision)))
        }
        ExecutionEvent::Rewound { to, .. } => (
            LogKind::You,
            trf("ui.log.rewound", &[("step", to.to_string())]).to_string(),
        ),
        ExecutionEvent::RequestsWithdrawn { requests, .. } => (
            LogKind::Event,
            trf("ui.log.withdrawn", &[("n", requests.len().to_string())]).to_string(),
        ),
        ExecutionEvent::HumanMessage {
            agent,
            text,
            attachments,
            ..
        } => {
            fact = LogFact::Instruction;
            let mut line = format!("→ {agent}: {}", first_line(text));
            if !attachments.is_empty() {
                line.push_str(&format!(
                    " ({})",
                    trf("ui.chats.images", &[("n", attachments.len().to_string())])
                ));
            }
            (LogKind::You, line)
        }
        ExecutionEvent::AgentError {
            step: s,
            agent,
            message,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = LogFact::Error;
            (LogKind::Event, format!("! {}", first_line(message)))
        }
        ExecutionEvent::Started { .. }
        | ExecutionEvent::CheckpointRestored { .. }
        | ExecutionEvent::WorkspacePrepared { .. }
        | ExecutionEvent::WorktreeCreated { .. }
        | ExecutionEvent::WorktreeRemoved { .. }
        | ExecutionEvent::WorktreeIntegrated { .. }
        | ExecutionEvent::AgentRegistered { .. }
        | ExecutionEvent::AgentStatusChanged { .. }
        | ExecutionEvent::AgentProgress { .. }
        | ExecutionEvent::AgentSessionStarted { .. }
        | ExecutionEvent::HarnessSessionId { .. }
        | ExecutionEvent::HumanMessageDelivered { .. }
        | ExecutionEvent::AgentTurnCompleted { .. } => {
            return None;
        }
    };
    Some(LogEntry {
        time,
        kind,
        text: text.trim_end().to_owned(),
        step,
        agent: who,
        fact,
    })
}

/// The text of a tool result: a string, or the usual `output` / `stdout` / `content` fields.
fn output_text(output: &Value) -> String {
    match output {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => ["output", "stdout", "content", "text"]
            .iter()
            .find_map(|k| other.get(k).and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| other.to_string()),
    }
}

fn snake_kind<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default()
}

// ---------------------------------------------------------------- diff

/// Parses a unified diff (`git diff` output, possibly several repositories) into files and lines.
pub fn parse_diff(text: &str) -> DiffData {
    let mut files: Vec<DiffFile> = Vec::new();
    let (mut old_no, mut new_no) = (0u32, 0u32);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let path = rest
                .split(" b/")
                .nth(1)
                .unwrap_or(rest.trim_start_matches("a/"))
                .to_owned();
            files.push(DiffFile {
                path,
                added: 0,
                removed: 0,
                lines: Vec::new(),
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if let Some(path) = line.strip_prefix("+++ b/") {
            file.path = path.to_owned();
        } else if line.starts_with("+++ ")
            || line.starts_with("--- ")
            || line.starts_with("index ")
            || line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("similarity index")
            || line.starts_with("rename ")
            || line.starts_with("old mode")
            || line.starts_with("new mode")
            || line.starts_with("Binary files")
            || line.starts_with("# repository:")
        {
        } else if line.starts_with("@@") {
            let (old, new) = hunk_starts(line);
            old_no = old;
            new_no = new;
            file.lines.push(DiffLine {
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                text: line.to_owned(),
            });
        } else if let Some(rest) = line.strip_prefix('+') {
            file.added += 1;
            file.lines.push(DiffLine {
                kind: DiffKind::Added,
                old_no: None,
                new_no: Some(new_no),
                text: rest.to_owned(),
            });
            new_no += 1;
        } else if let Some(rest) = line.strip_prefix('-') {
            file.removed += 1;
            file.lines.push(DiffLine {
                kind: DiffKind::Removed,
                old_no: Some(old_no),
                new_no: None,
                text: rest.to_owned(),
            });
            old_no += 1;
        } else if line.starts_with('\\') {
            // "\ No newline at end of file"
        } else {
            let rest = line.strip_prefix(' ').unwrap_or(line);
            file.lines.push(DiffLine {
                kind: DiffKind::Context,
                old_no: Some(old_no),
                new_no: Some(new_no),
                text: rest.to_owned(),
            });
            old_no += 1;
            new_no += 1;
        }
    }
    DiffData { files }
}

/// `@@ -12,5 +12,7 @@` -> (12, 12).
fn hunk_starts(line: &str) -> (u32, u32) {
    let mut old = 1;
    let mut new = 1;
    for part in line.split_whitespace() {
        let number = |p: &str| p.split(',').next().and_then(|n| n.parse::<u32>().ok());
        if let Some(rest) = part.strip_prefix('-') {
            old = number(rest).unwrap_or(old);
        } else if let Some(rest) = part.strip_prefix('+') {
            new = number(rest).unwrap_or(new);
        }
    }
    (old, new)
}

pub fn diff_stats(diff: &DiffData) -> DiffStats {
    DiffStats {
        files: diff.files.len() as u32,
        added: diff.files.iter().map(|f| f.added).sum(),
        removed: diff.files.iter().map(|f| f.removed).sum(),
    }
}

// ---------------------------------------------------------------- settings

/// Permission profile shown in the settings, from an agent's `permissions` block.
pub fn permission_profile(permissions: Option<&Value>) -> PermissionProfile {
    let rule = |key: &str| {
        permissions
            .and_then(|p| p.get(key))
            .map(|v| match v {
                Value::String(s) => s.clone(),
                Value::Array(_) => "list".to_owned(),
                _ => String::new(),
            })
            .unwrap_or_default()
    };
    match rule("edit_files").as_str() {
        "workspace" => PermissionProfile::WriteWorktree,
        "allow" => PermissionProfile::WriteHome,
        _ if matches!(rule("run_commands").as_str(), "allow" | "list") => {
            PermissionProfile::ReadPlusTools
        }
        _ => PermissionProfile::ReadOnly,
    }
}

pub fn agent_setting(entry: &ApiCatalogEntry) -> AgentSetting {
    let def = &entry.definition;
    AgentSetting {
        name: entry.name.clone(),
        harness: str_field(def, "harness").unwrap_or_default().to_owned(),
        model: str_field(def, "model").unwrap_or_default().to_owned(),
        permissions: permission_profile(def.get("permissions")),
        scope: scope(&entry.scope),
    }
}

/// `true` when two paths name the same file (the service may write `\\` or `/`).
pub fn same_path(a: &str, b: &str) -> bool {
    a.replace('\\', "/") == b.replace('\\', "/")
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// A permission rule as text: a mode (`ask`) or its allowed patterns joined by commas.
fn rule_text(rule: &Value) -> String {
    match rule {
        Value::String(mode) => mode.clone(),
        Value::Array(_) => strings(Some(rule)).join(", "),
        other => other.to_string(),
    }
}

/// Every field of an agent file in readable form. `diagnostics` are all the diagnostics of the
/// catalog; only those of this file are kept.
pub fn agent_detail(entry: &ApiCatalogEntry, diagnostics: &[ApiDiagnostic]) -> AgentDetail {
    use honeypot_core::{AgentOption, HarnessKind};
    let def = &entry.definition;
    let text = |key: &str| str_field(def, key).map(str::to_owned);
    let harness = text("harness").unwrap_or_default();
    let tools = def.get("tools");
    let tools_allow = tools
        .and_then(|t| t.get("allow"))
        .filter(|v| v.is_array())
        .map(|v| strings(Some(v)));
    let tools_deny = strings(tools.and_then(|t| t.get("deny")));
    let skills = strings(def.get("skills"));
    let mcp_servers: Vec<McpLine> = def
        .get("mcp_servers")
        .and_then(Value::as_array)
        .map(|servers| {
            servers
                .iter()
                .map(|s| {
                    let transport = str_field(s, "type").unwrap_or("stdio").to_owned();
                    let target = match str_field(s, "url") {
                        Some(url) => url.to_owned(),
                        None => {
                            std::iter::once(str_field(s, "command").unwrap_or_default().to_owned())
                                .chain(strings(s.get("args")))
                                .collect::<Vec<_>>()
                                .join(" ")
                        }
                    };
                    McpLine {
                        name: str_field(s, "name").unwrap_or_default().to_owned(),
                        transport,
                        target,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let user_settings = def
        .get("user_settings")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let permissions = [
        "edit_files",
        "run_commands",
        "network",
        "delete_files",
        "git_push",
    ]
    .iter()
    .filter_map(|key| {
        def.get("permissions")
            .and_then(|p| p.get(*key))
            .map(|rule| ((*key).to_owned(), rule_text(rule)))
    })
    .collect();
    let unsupported = serde_json::from_value::<HarnessKind>(Value::String(harness.clone()))
        .map(|kind| {
            [
                (AgentOption::McpServers, !mcp_servers.is_empty()),
                (AgentOption::Skills, !skills.is_empty()),
                (AgentOption::ToolsAllow, tools_allow.is_some()),
                (AgentOption::ToolsDeny, !tools_deny.is_empty()),
                (AgentOption::NoUserSettings, !user_settings),
            ]
            .into_iter()
            .filter(|(option, used)| *used && !kind.supports(*option))
            .map(|(option, _)| option.field().to_owned())
            .collect()
        })
        .unwrap_or_default();
    AgentDetail {
        name: entry.name.clone(),
        scope: scope(&entry.scope),
        file: entry.path.clone(),
        harness,
        model: text("model"),
        effort: text("effort"),
        permissions,
        user_settings,
        tools_allow,
        tools_deny,
        skills,
        mcp_servers,
        fallback: text("fallback"),
        instructions: text("instructions").unwrap_or_default(),
        diagnostics: diagnostics
            .iter()
            .filter(|d| d.path.as_deref().is_some_and(|p| same_path(p, &entry.path)))
            .map(|d| d.message.clone())
            .collect(),
        unsupported,
    }
}

pub fn project_settings(project: &ApiProject, agents: &[ApiCatalogEntry]) -> ProjectSettings {
    ProjectSettings {
        id: project.id.clone(),
        home: project.home_dir.clone().unwrap_or_default(),
        repos: project
            .repos
            .iter()
            .map(|r| RepoSetting {
                name: r.name.clone(),
                path: r.path.clone(),
                // `setup` is not in the project list of the API.
                setup: String::new(),
            })
            .collect(),
        agents: agents.iter().map(agent_setting).collect(),
    }
}

// ---------------------------------------------------------------- agent sessions and chats

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct ApiLive {
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub accepts_images: bool,
    #[serde(default)]
    pub queues_mid_turn: bool,
}

impl From<ApiLive> for LiveSession {
    fn from(live: ApiLive) -> Self {
        LiveSession {
            busy: live.busy,
            accepts_images: live.accepts_images,
            queues_mid_turn: live.queues_mid_turn,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiSession {
    pub agent: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub messages: usize,
    #[serde(default)]
    pub live: Option<ApiLive>,
}

pub fn agent_session(session: ApiSession) -> AgentSession {
    AgentSession {
        agent: session.agent,
        name: session.name,
        step: session.step,
        harness: session.harness,
        model: session.model,
        messages: session.messages,
        live: session.live.map(Into::into),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiTranscript {
    pub agent: String,
    #[serde(default)]
    pub live: Option<ApiLive>,
    #[serde(default)]
    pub entries: Vec<Value>,
}

/// Transcript entries; an entry of a kind this app does not know (a newer service) is skipped.
pub fn transcript_entries(raw: &[Value]) -> Vec<TranscriptEntry> {
    raw.iter()
        .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
        .collect()
}

pub fn agent_transcript(transcript: ApiTranscript) -> AgentTranscript {
    AgentTranscript {
        entries: transcript_entries(&transcript.entries),
        agent: transcript.agent,
        live: transcript.live.map(Into::into),
    }
}

/// Body of `POST .../messages`: the text and the images in base64.
pub fn message_body(message: &OutgoingMessage) -> Value {
    use base64::Engine as _;
    let images: Vec<Value> = message
        .images
        .iter()
        .map(|image| {
            json!({
                "media_type": image.media_type,
                "data": base64::engine::general_purpose::STANDARD.encode(&image.bytes),
            })
        })
        .collect();
    json!({ "text": message.text, "images": images })
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiSent {
    pub delivery: MessageDelivery,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiChat {
    pub id: ChatId,
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    /// Agent definition (`chat` by default).
    #[serde(default)]
    pub agent: Option<String>,
    pub last_activity: Timestamp,
    #[serde(default)]
    pub live: Option<ApiLive>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiChatDetail {
    #[serde(flatten)]
    pub chat: ApiChat,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub entries: Vec<Value>,
}

/// Body of `POST /projects/{p}/chats`: only what the human chose (the rest comes from the
/// `chat` agent).
pub fn new_chat_body(options: &NewChat) -> Value {
    let mut body = serde_json::Map::new();
    let mut put = |key: &str, value: &Option<String>| {
        if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            body.insert(key.to_owned(), json!(value));
        }
    };
    put("agent", &options.agent);
    put("harness", &options.harness);
    put("model", &options.model);
    Value::Object(body)
}

/// `claude · sonnet`.
pub fn harness_label(harness: &str, model: Option<&str>) -> String {
    match model {
        Some(model) if !model.is_empty() => format!("{harness} · {model}"),
        _ => harness.to_owned(),
    }
}

/// A chat of the list. An untitled chat has an empty title: the screen names it.
pub fn chat_summary(chat: &ApiChat, now: Timestamp) -> ChatSummary {
    ChatSummary {
        id: chat.id.clone(),
        title: chat.title.clone().unwrap_or_default(),
        agent: harness_label(&chat.harness, chat.model.as_deref()),
        agent_def: chat.agent.clone().unwrap_or_else(|| "chat".to_owned()),
        minutes_ago: minutes_between(chat.last_activity, now),
    }
}

pub fn chat_detail(detail: ApiChatDetail, now: Timestamp) -> ChatDetail {
    let entries = transcript_entries(&detail.entries);
    ChatDetail {
        summary: chat_summary(&detail.chat, now),
        live: detail.chat.live.map(Into::into),
        // The engine does not track files: they come from the tool calls of the conversation.
        writing: crate::facts::chat_writing(&entries, detail.chat.live.is_some_and(|l| l.busy)),
        changed: crate::facts::chat_changed(&entries, &detail.home),
        home: detail.home,
        entries,
    }
}

#[cfg(test)]
mod tests;
