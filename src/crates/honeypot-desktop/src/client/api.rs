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
use crate::i18n::trf;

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
    /// The parent task, on a workstream.
    #[serde(default)]
    pub parent: Option<ParentRef>,
    /// What the workstreams add up to, on a parent.
    #[serde(default)]
    pub workstreams: Option<super::workstreams::ApiBrief>,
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
    /// The parent task, on the items of a workstream.
    #[serde(default)]
    pub parent: Option<ParentRef>,
    /// The decision waits longer than the human-wait threshold (older services: never).
    #[serde(default)]
    pub overdue: bool,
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
    pub parent: Option<ParentRef>,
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

/// A workstream launch waiting for the human (`launches` of `GET /inbox`).
#[derive(Debug, Clone, Deserialize)]
pub struct ApiLaunchItem {
    pub project: ProjectId,
    #[serde(default)]
    pub project_name: Option<String>,
    pub task: TaskId,
    pub title: String,
    #[serde(default)]
    pub orchestration: Option<String>,
    #[serde(default)]
    pub feedback: Option<String>,
    pub requested_at: Timestamp,
    #[serde(default)]
    pub parent: Option<ParentRef>,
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
    pub launches: Vec<ApiLaunchItem>,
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
                "asleep" => {
                    LaneStatus::WaitingFor(crate::i18n::tr("ui.lane.its_agents").to_string())
                }
                _ if waiting.contains(&agent.name) => {
                    LaneStatus::WaitingFor(crate::i18n::tr("ui.lane.you").to_string())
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
        parent: task.parent.clone(),
        // The list itself is read on its own (`GET .../workstreams`).
        workstreams: task.workstreams.as_ref().map(|brief| TaskWorkstreams {
            family: brief.family,
            items: Vec::new(),
        }),
    }
}

/// Times and reasons of an execution for the Home dashboard. `steps` are its step views.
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
            options: Vec::new(),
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
        link: item.parent.clone().map(|parent| DecisionLink {
            parent,
            agent: p.agent.clone(),
            escalation: None,
        }),
        overdue: item.overdue,
    }
}

/// A workstream launch as an inbox decision: its id and task are the workstream task.
pub fn launch_decision(item: &ApiLaunchItem, now: Timestamp) -> Decision {
    Decision {
        id: RequestId::from(format!("launch-{}", item.task.as_str()).as_str()),
        execution: ExecutionId::from(""),
        task: item.task.clone(),
        task_title: item.title.clone(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: StepId::from(""),
        minutes_ago: minutes_between(item.requested_at, now),
        body: DecisionBody::LaunchApproval {
            title: item.title.clone(),
            orchestration: item.orchestration.clone(),
            feedback: item.feedback.clone(),
        },
        link: item.parent.clone().map(|parent| DecisionLink {
            parent,
            agent: None,
            escalation: None,
        }),
        overdue: false,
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
        link: item.parent.clone().map(|parent| DecisionLink {
            parent,
            agent: item.agent.clone(),
            escalation: None,
        }),
        overdue: false,
    })
}

/// Fills the agent and the escalation of the `ask_parent` decisions from the routed questions
/// of their parent.
pub fn enrich_routed(decisions: &mut [Decision], questions: &[RoutedQuestion]) {
    for decision in decisions {
        let Some(link) = decision.link.as_mut() else {
            continue;
        };
        let Some(question) = questions.iter().find(|q| q.request == decision.id) else {
            continue;
        };
        link.agent = Some(question.agent.clone());
        link.escalation = question.escalated.map(|why| Escalation {
            why,
            note: question.escalation_note.clone(),
        });
    }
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
        link: None,
        overdue: false,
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
            let tests = crate::viewmodel::test_counts(&output);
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
        | ExecutionEvent::AgentRegistered { .. }
        | ExecutionEvent::AgentStatusChanged { .. }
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
        writing: crate::viewmodel::chat_writing(&entries, detail.chat.live.is_some_and(|l| l.busy)),
        changed: crate::viewmodel::chat_changed(&entries, &detail.home),
        home: detail.home,
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    const FLOW: &str = r#"{"name": "fake-flow", "description": "Plan then review", "steps": [
        {"id": "spec", "type": "agent", "agent": "fake-analyst"},
        {"id": "plan-review", "type": "human_gate", "kind": "review"},
        {"id": "impl", "type": "supervised", "supervisor": "boss", "allowed_agents": ["dev"]}
    ]}"#;

    fn execution_json() -> Value {
        json!({
            "id": "e1", "project": "demo", "task": "t1", "orchestration": "fake-flow",
            "status": "waiting_review", "reason": null, "live": true,
            "steps": {
                "spec": {"state": "succeeded", "reason": null, "updated_at": "2026-12-01T10:05:00Z",
                    "started_at": "2026-12-01T10:01:00Z", "ended_at": "2026-12-01T10:05:00Z"},
                "plan-review": {"state": "waiting_human", "reason": null, "updated_at": "2026-12-01T10:06:00Z",
                    "started_at": "2026-12-01T10:05:00Z"},
                "plan-review.inner": {"state": "running", "reason": null, "updated_at": "2026-12-01T10:06:00Z"}
            },
            "pending": [{
                "request": "r1", "step": "plan-review", "kind": "review", "prompt": "Check plan.md",
                "agent": null, "tool": null, "input": null, "seq": 7,
                "requested_at": "2026-12-01T10:06:00Z"
            }],
            "artifacts": [{"step": "spec", "name": "plan.md", "seq": 5, "written_at": "2026-12-01T10:05:00Z"}],
            "checkpoints": [{"step": "spec", "repo": "app", "git_ref": "abc", "seq": 2, "created_at": "2026-12-01T10:01:00Z"}],
            "started_at": "2026-12-01T10:00:00Z",
            "updated_at": "2026-12-01T10:06:00Z"
        })
    }

    fn task_json(id: &str, depends_on: &[&str], blocked: bool) -> Value {
        json!({
            "id": id, "project": "demo", "project_name": "Demo app", "title": format!("Task {id}"), "description": "",
            "success_criteria": ["It works"], "ticket_url": null, "external_content": false,
            "depends_on": depends_on, "blocked": blocked, "column": "to_review",
            "latest_execution": "e1", "status": "waiting_review",
            "created_at": "2026-12-01T09:00:00Z", "updated_at": "2026-12-01T09:00:00Z"
        })
    }

    #[test]
    fn execution_view_follows_the_orchestration_order() {
        let exec: ApiExecution = serde_json::from_value(execution_json()).unwrap();
        let def: Value = serde_json::from_str(FLOW).unwrap();
        let view = execution_view(&exec, Some(&def), ts("2026-12-01T10:10:00Z"));
        let ids: Vec<&str> = view.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["spec", "plan-review", "impl"]);
        assert_eq!(view.steps[0].state, StepState::Succeeded);
        assert_eq!(view.steps[1].kind, StepKind::HumanGate);
        assert_eq!(view.steps[2].state, StepState::Queued);
        assert_eq!(view.steps[0].started_at, Some(ts("2026-12-01T10:01:00Z")));
        assert_eq!(view.steps[0].ended_at, Some(ts("2026-12-01T10:05:00Z")));
        assert_eq!(view.steps[1].started_at, Some(ts("2026-12-01T10:05:00Z")));
        assert_eq!(view.steps[1].ended_at, None);
        assert_eq!(view.steps[2].started_at, None);
        assert_eq!(view.steps[2].detail, "boss → dev");
        assert_eq!(view.current_step, 1);
        assert_eq!(view.minutes, 10);
        assert_eq!(view.repos, ["app"]);
        assert_eq!(view.checkpoints[0].minutes_ago, 9);
        assert_eq!(view.artifacts.last().unwrap().produced_by, Producer::Engine);
        assert_eq!(
            view.artifacts[0].produced_by,
            Producer::Agent("spec".into())
        );
    }

    #[test]
    fn steps_without_definition_come_from_the_records() {
        let exec: ApiExecution = serde_json::from_value(execution_json()).unwrap();
        let steps = step_views(&exec, None);
        let ids: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["plan-review", "spec"]);
    }

    #[test]
    fn task_card_carries_progress_badges_and_dependency() {
        let exec: ApiExecution = serde_json::from_value(execution_json()).unwrap();
        let def: Value = serde_json::from_str(FLOW).unwrap();
        let first: ApiTask = serde_json::from_value(task_json("t0", &[], false)).unwrap();
        let task: ApiTask = serde_json::from_value(task_json("t1", &["t0"], true)).unwrap();
        let all = vec![first, task.clone()];
        let card = task_card(
            &task,
            Some(&exec),
            Some(&def),
            &all,
            ts("2026-12-01T10:10:00Z"),
        );
        assert_eq!(card.orchestration, "fake-flow");
        assert_eq!(card.project_label(), "Demo app");
        assert_eq!(card.status, Some(ExecutionStatus::WaitingReview));
        assert_eq!((card.steps_done, card.steps_total), (1, 3));
        assert_eq!(card.human_step, Some(1));
        assert_eq!(card.current_step.as_deref(), Some("plan-review"));
        assert_eq!(card.badges, [Badge::BlockedBy(1), Badge::InReviewStep]);
        assert_eq!(card.depends_on_title.as_deref(), Some("Task t0"));
        let counters = counters(&all, None);
        assert_eq!((counters.running, counters.queued), (0, 0));
        assert_eq!(active_tasks(&all, &ProjectId::from("demo")), 2);
    }

    #[test]
    fn kanban_json_flattens_the_columns() {
        let kanban: ApiKanban = serde_json::from_value(json!({
            "project": null,
            "columns": [
                {"column": "todo", "tasks": [task_json("a", &[], false)]},
                {"column": "in_progress", "tasks": []},
                {"column": "to_review", "tasks": [task_json("b", &[], false)]}
            ]
        }))
        .unwrap();
        let ids: Vec<String> = kanban.tasks().iter().map(|t| t.id.to_string()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn inbox_items_become_decisions() {
        let inbox: ApiInbox = serde_json::from_value(json!({
            "items": [
                {"request": "r1", "step": "dev", "kind": "permission", "prompt": null,
                 "agent": "dev", "tool": "Bash", "input": {"command": "npm test"}, "seq": 3,
                 "requested_at": "2026-12-01T10:00:00Z", "execution": "e1", "project": "demo",
                 "task": "t1", "task_title": "Login"},
                {"request": "r2", "step": "ask", "kind": "ask_human", "prompt": "Which DB?",
                 "seq": 4, "requested_at": "2026-12-01T10:02:00Z", "execution": "e1",
                 "project": "demo", "task": "t1", "task_title": null}
            ],
            "proposals": []
        }))
        .unwrap();
        let now = ts("2026-12-01T10:05:00Z");
        let first = decision(&inbox.items[0], now);
        assert_eq!(first.minutes_ago, 5);
        assert_eq!(
            first.body,
            DecisionBody::Permission {
                agent: "dev".into(),
                command: "Bash: npm test".into(),
                reason: String::new(),
                tool: "Bash".into(),
                input: json!({"command": "npm test"}),
            }
        );
        let second = decision(&inbox.items[1], now);
        assert_eq!(second.task_title, "");
        assert!(
            matches!(second.body, DecisionBody::Question { ref text, .. } if text == "Which DB?")
        );
    }

    #[test]
    fn alerts_and_overdue_are_read_and_an_older_service_still_works() {
        let inbox: ApiInbox = serde_json::from_value(json!({
            "items": [
                {"request": "r1", "step": "dev", "kind": "ask_human", "prompt": "?", "seq": 1,
                 "requested_at": "2026-12-01T05:00:00Z", "execution": "e1", "project": "demo",
                 "task": "t1", "overdue": true},
                {"request": "r2", "step": "dev", "kind": "ask_human", "prompt": "?", "seq": 2,
                 "requested_at": "2026-12-01T10:00:00Z", "execution": "e1", "project": "demo",
                 "task": "t1"}
            ],
            "alerts": [
                {"id": "a1", "rule": "repeated_error", "execution": "e1", "project": "demo",
                 "task": "t1", "task_title": "Login", "step": "tests", "agent": "dev",
                 "since": "2026-12-01T10:00:00Z",
                 "details": {"count": 4, "error": "test x failed"}},
                {"id": "a2", "rule": "from_the_future", "execution": "e1", "project": "demo",
                 "task": "t1", "since": "2026-12-01T10:00:00Z"},
                {"id": "a3", "rule": "no_progress", "execution": "e2", "project": "demo",
                 "task": "t2", "since": "2026-12-01T09:40:00Z", "agent": null,
                 "parent": {"project": "demo", "task": "t0", "found": true, "title": "Parent"},
                 "details": {"minutes": 25}}
            ]
        }))
        .unwrap();
        let now = ts("2026-12-01T10:05:00Z");
        assert!(decision(&inbox.items[0], now).overdue);
        assert!(!decision(&inbox.items[1], now).overdue);
        let alerts: Vec<Decision> = inbox
            .alerts
            .iter()
            .filter_map(|a| alert_decision(a, now))
            .collect();
        // The unknown rule is skipped.
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].id.as_str(), "a1");
        assert_eq!(alerts[0].minutes_ago, 5);
        assert_eq!(alerts[0].step.as_str(), "tests");
        assert_eq!(
            alerts[0].body,
            DecisionBody::StuckAlert {
                rule: StallRule::RepeatedError,
                agent: Some("dev".into()),
                details: StallDetails {
                    count: Some(4),
                    error: Some("test x failed".into()),
                    ..StallDetails::default()
                },
            }
        );
        assert!(alerts[0].link.is_none());
        assert_eq!(alerts[1].link.as_ref().unwrap().parent.task.as_str(), "t0");
        assert!(matches!(
            alerts[1].body,
            DecisionBody::StuckAlert { agent: None, .. }
        ));
        // An older service sends neither `alerts` nor `overdue`.
        let old: ApiInbox = serde_json::from_value(json!({"items": []})).unwrap();
        assert!(old.alerts.is_empty());
    }

    #[test]
    fn answers_map_to_the_api_bodies() {
        let body = |answer: Answer, comment: Option<&str>| {
            answer_body(&AnswerRequest {
                answer,
                comment: comment.map(str::to_owned),
            })
        };
        assert_eq!(
            body(Answer::Allow(PermissionScope::Project), None).unwrap(),
            json!({"decision": "allow_always_project"})
        );
        assert_eq!(
            body(Answer::Allow(PermissionScope::Agent), None).unwrap(),
            json!({"decision": "allow_always_agent"})
        );
        assert_eq!(
            body(Answer::RequestChanges, Some("redo")).unwrap(),
            json!({"kind": "reject", "feedback": "redo"})
        );
        assert_eq!(
            body(Answer::Approve, Some("  ")).unwrap(),
            json!({"kind": "approve", "comment": null})
        );
        assert_eq!(
            body(Answer::Reply("yes".into()), None).unwrap(),
            json!({"kind": "reply", "text": "yes"})
        );
        assert_eq!(body(Answer::PauseTask, None), None);
    }

    #[test]
    fn workspace_and_checkpoints_of_an_execution() {
        let mut raw = execution_json();
        raw["checkpoints"] = json!([
            {"step": "spec", "repo": "app", "git_ref": "a1", "created_at": "2026-12-01T10:01:00Z"},
            {"step": "spec", "repo": "lib", "git_ref": "b1", "created_at": "2026-12-01T10:01:00Z"},
            {"step": "impl", "repo": "app", "git_ref": "a2", "created_at": "2026-12-01T10:07:00Z"},
            {"step": "spec", "repo": "app", "git_ref": "a3", "created_at": "2026-12-01T10:08:00Z"}
        ]);
        raw["workspace"] = json!({"mode": "current_branch", "repos": [
            {"name": "app", "branch": "main", "workdir": "/w/app"},
            {"name": "lib", "branch": "main", "workdir": "/w/lib"}
        ]});
        let exec: ApiExecution = serde_json::from_value(raw).unwrap();
        let view = execution_view(&exec, None, ts("2026-12-01T10:10:00Z"));
        assert_eq!(view.mode, WorkMode::CurrentBranch);
        assert_eq!(view.branch.as_deref(), Some("main"));
        assert_eq!(view.repos, ["app", "lib"]);
        // One per step, newest first; the id is the step to go back before.
        let ids: Vec<&str> = view.checkpoints.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["spec", "impl"]);
        assert_eq!(view.checkpoints[0].minutes_ago, 2);
        assert_eq!(
            view.checkpoints[1].label,
            CheckpointLabel::BeforeStep("impl".into())
        );
        // Without a workspace (older journal): the worktree mode, repos from the checkpoints.
        let old: ApiExecution = serde_json::from_value(execution_json()).unwrap();
        let view = execution_view(&old, None, ts("2026-12-01T10:10:00Z"));
        assert_eq!((view.mode, view.branch.clone()), (WorkMode::Worktree, None));
        assert_eq!(view.repos, ["app"]);
    }

    #[test]
    fn lanes_follow_the_agents_and_their_tool_calls() {
        let call = |agent: &str, tool: &str| ExecutionEvent::ToolCall {
            step: "dev".into(),
            agent: agent.into(),
            tool: tool.into(),
            input: Value::Null,
            call_id: None,
        };
        let mut activity = AgentActivity::default();
        for event in [
            call("dev", "Read"),
            call("dev", "Grep"),
            call("dev", "Edit"),
            call("dev", "Bash"),
            call("boss", "mcp__honeypot__list_agents"),
        ] {
            activity.record(&event);
        }
        let agents: ApiAgents = serde_json::from_value(json!({"execution": "e1", "live": true,
            "agents": [
                {"id": "a1", "name": "boss", "step": "dev", "role": "supervisor", "status": "running", "harness": "claude", "last_activity_at": "2026-12-02T10:00:00Z"},
                {"id": "a2", "name": "dev", "step": "dev", "role": "sub_agent", "status": "running", "harness": "codex"},
                {"id": "a3", "name": "qa", "step": "dev", "role": "sub_agent", "status": "queued", "harness": "claude"},
                {"id": "a4", "name": "old", "step": "spec", "role": "step", "status": "succeeded"}
            ]}))
        .unwrap();
        let lanes = lanes(&agents.agents, &activity, &["boss".to_owned()]);
        assert_eq!(lanes.len(), 4);
        assert!(matches!(lanes[0].status, LaneStatus::WaitingFor(_)));
        assert_eq!(lanes[0].blocks, [(BlockKind::Mcp, 1)]);
        assert_eq!(lanes[1].harness, "codex");
        assert_eq!(
            lanes[1].blocks,
            [
                (BlockKind::Read, 2),
                (BlockKind::Write, 1),
                (BlockKind::Command, 1)
            ]
        );
        assert_eq!(lanes[1].status, LaneStatus::RunningTests);
        assert_eq!(lanes[2].status, LaneStatus::WaitingFor("claude".into()));
        assert!(lanes[2].blocks.is_empty());
        assert_eq!(lanes[3].status, LaneStatus::Finished);
        assert_eq!(
            lanes[0].last_activity,
            Some("2026-12-02T10:00:00Z".parse().unwrap())
        );
        assert_eq!(lanes[3].last_activity, None);
    }

    #[test]
    fn lanes_of_an_ended_execution_are_finished() {
        // As the service rebuilds them from the journal once the execution is over.
        let agents: ApiAgents = serde_json::from_value(json!({"execution": "e1", "live": false,
            "agents": [
                {"id": "lead-1", "name": "lead", "step": "dev", "role": "supervisor", "status": "succeeded", "harness": "claude"},
                {"id": "dev-2", "name": "dev", "step": "dev", "role": "sub_agent", "status": "failed", "parent": "lead-1", "harness": "codex"}
            ]}))
        .unwrap();
        let lanes = lanes(&agents.agents, &AgentActivity::default(), &[]);
        assert_eq!(lanes.len(), 2);
        assert!(lanes.iter().all(|l| l.status == LaneStatus::Finished));
        assert_eq!(lanes[1].harness, "codex");
    }

    #[test]
    fn harness_usage_and_planned_launches() {
        let harnesses: ApiHarnesses = serde_json::from_value(json!({"total_limit": 4, "running": 3,
            "harnesses": [
                {"quota": "claude", "harness": "claude", "account": null, "running": 2, "waiting": 0, "queued": 1, "limit": 3, "paused": false},
                {"quota": "codex/work", "harness": "codex", "account": "work", "running": 1, "waiting": 0, "queued": 0, "limit": null, "paused": false}
            ]}))
        .unwrap();
        let counters = counters(&[], Some(&harnesses));
        assert_eq!(
            counters.harnesses,
            [
                HarnessUsage {
                    name: "claude".into(),
                    used: 2,
                    total: 3
                },
                HarnessUsage {
                    name: "codex/work".into(),
                    used: 1,
                    total: 1
                }
            ]
        );
        assert!(super::counters(&[], None).harnesses.is_empty());

        let now = ts("2026-12-01T10:00:00Z");
        assert_eq!(
            parse_local_time("2026-12-02T08:00:00Z", now).unwrap(),
            ts("2026-12-02T08:00:00Z")
        );
        let local = parse_local_time("2026-12-02 09:00", now).unwrap();
        assert_eq!(
            local
                .to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string(),
            "2026-12-02 09:00"
        );
        assert!(parse_local_time("09:30", now).is_ok());
        assert_eq!(
            parse_local_time(" tomorrow ", now),
            Err(ClientError::BadDate("tomorrow".into()))
        );

        let mut raw = task_json("t1", &[], false);
        raw["scheduled"] = json!({"at": "2026-12-02T08:00:00Z", "orchestration": "fake-flow",
            "mode": "worktree", "repos": null, "scheduled_at": "2026-12-01T09:00:00Z"});
        let task: ApiTask = serde_json::from_value(raw).unwrap();
        let card = task_card(&task, None, None, std::slice::from_ref(&task), now);
        assert_eq!(card.badges, [Badge::Scheduled(ts("2026-12-02T08:00:00Z"))]);
    }

    #[test]
    fn errors_keep_the_api_code() {
        assert_eq!(error_from(401, ""), ClientError::Unauthorized);
        assert_eq!(
            error_from(
                409,
                r#"{"error": {"code": "execution_active", "message": "busy"}}"#
            ),
            ClientError::Api {
                code: "execution_active".into(),
                message: "busy".into()
            }
        );
        assert_eq!(
            error_from(500, "oops"),
            ClientError::BadResponse("HTTP 500".into())
        );
    }

    #[test]
    fn journal_events_become_log_lines() {
        let envelope: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
            "v": 1, "seq": 3, "ts": "2026-12-01T10:00:00Z",
            "event": {"type": "tool_call", "step": "dev", "agent": "dev-1", "tool": "Bash",
                      "input": {"command": "cargo test"}}
        }))
        .unwrap();
        let entry = log_entry(&envelope).unwrap();
        assert_eq!(entry.kind, LogKind::Command);
        // The agent has its own column: the text no longer repeats it.
        assert_eq!(entry.text, "Bash  cargo test");
        assert_eq!(entry.agent.as_deref(), Some("dev-1"));
        assert_eq!(entry.step.as_deref(), Some("dev"));
        assert_eq!(entry.fact, LogFact::Ran("cargo test".into()));
        assert_eq!(entry.time.len(), 5);

        let message: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
            "v": 1, "seq": 4, "ts": "2026-12-01T10:00:00Z",
            "event": {"type": "agent_message", "step": "dev", "agent": "dev-1",
                      "text": "Done.\nAll green."}
        }))
        .unwrap();
        let entry = log_entry(&message).unwrap();
        assert_eq!(entry.kind, LogKind::Message);
        assert_eq!(entry.text, "Done.…");

        let started: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
            "v": 1, "seq": 1, "ts": "2026-12-01T10:00:00Z",
            "event": {"type": "started", "task": "t1", "resolved_config": {}}
        }))
        .unwrap();
        assert!(log_entry(&started).is_none());
    }

    #[test]
    fn unified_diff_is_parsed_with_line_numbers() {
        let text = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -3,3 +3,4 @@ fn main\n keep\n-old\n+new\n+more\n tail\ndiff --git a/README.md b/README.md\nnew file mode 100644\n--- /dev/null\n+++ b/README.md\n@@ -0,0 +1 @@\n+hello\n";
        let diff = parse_diff(text);
        assert_eq!(diff.files.len(), 2);
        let a = &diff.files[0];
        assert_eq!(a.path, "src/a.rs");
        assert_eq!((a.added, a.removed), (2, 1));
        assert_eq!(a.lines[0].kind, DiffKind::Hunk);
        assert_eq!(a.lines[1].old_no, Some(3));
        assert_eq!(a.lines[2].kind, DiffKind::Removed);
        assert_eq!(a.lines[2].old_no, Some(4));
        assert_eq!(a.lines[3].new_no, Some(4));
        assert_eq!(a.lines[5].new_no, Some(6));
        assert_eq!(diff.files[1].path, "README.md");
        assert_eq!(diff.files[1].lines[1].new_no, Some(1));
        let stats = diff_stats(&diff);
        assert_eq!((stats.files, stats.added, stats.removed), (2, 3, 1));
    }

    #[test]
    fn agents_map_to_settings() {
        let entry: ApiCatalogEntry = serde_json::from_value(json!({
            "name": "dev", "scope": "project", "path": "agents/dev.yaml",
            "definition": {"name": "dev", "harness": "claude", "model": "sonnet",
                           "permissions": {"edit_files": "workspace"}}
        }))
        .unwrap();
        let agent = agent_setting(&entry);
        assert_eq!(agent.harness, "claude");
        assert_eq!(agent.permissions, PermissionProfile::WriteWorktree);
        assert_eq!(agent.scope, Scope::Project);
        assert_eq!(
            permission_profile(Some(&json!({"run_commands": ["cargo *"]}))),
            PermissionProfile::ReadPlusTools
        );
        assert_eq!(permission_profile(None), PermissionProfile::ReadOnly);
    }

    #[test]
    fn agent_detail_reads_every_field_and_flags_unsupported_ones() {
        let entry: ApiCatalogEntry = serde_json::from_value(json!({
            "name": "dev", "scope": "project", "path": "agents\\dev.yaml",
            "definition": {
                "name": "dev", "harness": "codex", "model": "gpt-5", "effort": "high",
                "instructions": "Write Rust.", "skills": ["rust"],
                "user_settings": false,
                "tools": {"allow": ["Read"], "deny": ["WebSearch"]},
                "permissions": {"run_commands": ["cargo *"], "edit_files": "workspace"},
                "mcp_servers": [
                    {"name": "git", "command": "uvx", "args": ["mcp-git"]},
                    {"name": "docs", "type": "http", "url": "https://x.test/mcp"}
                ]
            }
        }))
        .unwrap();
        let diagnostics = vec![
            ApiDiagnostic {
                severity: "warning".into(),
                path: Some("agents/dev.yaml".into()),
                message: "careful".into(),
            },
            ApiDiagnostic {
                severity: "error".into(),
                path: Some("agents/other.yaml".into()),
                message: "elsewhere".into(),
            },
        ];
        let agent = agent_detail(&entry, &diagnostics);
        assert_eq!(agent.scope, Scope::Project);
        assert_eq!(agent.effort.as_deref(), Some("high"));
        assert_eq!(
            agent.permissions,
            vec![
                ("edit_files".to_owned(), "workspace".to_owned()),
                ("run_commands".to_owned(), "cargo *".to_owned())
            ]
        );
        assert_eq!(agent.mcp_servers[0].target, "uvx mcp-git");
        assert_eq!(agent.mcp_servers[1].transport, "http");
        assert_eq!(agent.tools_allow, Some(vec!["Read".to_owned()]));
        assert_eq!(agent.diagnostics, vec!["careful".to_owned()]);
        // Codex honours MCP servers and `tools.deny` only.
        assert_eq!(
            agent.unsupported,
            vec!["skills", "tools.allow", "user_settings"]
        );
        let claude = ApiCatalogEntry {
            definition: json!({"harness": "claude", "skills": ["x"]}),
            ..entry
        };
        let agent = agent_detail(&claude, &[]);
        assert!(agent.unsupported.is_empty());
        assert!(agent.user_settings);
        assert_eq!(agent.tools_allow, None);
    }

    #[test]
    fn orchestration_summary_reads_the_definition() {
        let entry = ApiCatalogEntry {
            name: "fake-flow".into(),
            scope: "root".into(),
            path: "orchestrations/fake-flow.yaml".into(),
            definition: serde_json::from_str(FLOW).unwrap(),
        };
        let summary = orchestration_summary(&entry, None, true);
        assert_eq!(summary.description, "Plan then review");
        assert_eq!(summary.steps.len(), 3);
        assert_eq!(summary.scope, Scope::Global);
        assert!(summary.yaml.contains("fake-analyst"));
    }

    #[test]
    fn sessions_and_transcripts_are_read_and_unknown_entries_skipped() {
        let session: ApiSession = serde_json::from_value(json!({
            "agent": "dev-1", "name": "dev", "step": "implementation", "harness": "claude",
            "model": "sonnet", "started_at": "2026-05-01T10:00:00Z", "messages": 3,
            "live": { "busy": true, "accepts_images": true, "queues_mid_turn": false }
        }))
        .unwrap();
        let session = agent_session(session);
        assert_eq!(session.agent, "dev-1");
        assert_eq!(session.model.as_deref(), Some("sonnet"));
        assert_eq!(
            session.live,
            Some(LiveSession {
                busy: true,
                accepts_images: true,
                queues_mid_turn: false
            })
        );

        let transcript: ApiTranscript = serde_json::from_value(json!({
            "agent": "dev-1",
            "live": null,
            "entries": [
                { "seq": 1, "ts": "2026-05-01T10:00:00Z", "kind": "session_started", "step": "implementation", "name": "dev", "harness": "claude" },
                { "seq": 2, "ts": "2026-05-01T10:00:01Z", "kind": "a_kind_from_the_future" },
                { "seq": 3, "ts": "2026-05-01T10:00:02Z", "kind": "agent_message", "text": "Done." },
                { "seq": 4, "ts": "2026-05-01T10:00:03Z", "kind": "human_message", "id": "m1",
                  "text": "Thanks", "delivery": "next_turn", "delivered": false }
            ]
        }))
        .unwrap();
        let transcript = agent_transcript(transcript);
        assert_eq!(transcript.live, None);
        let seqs: Vec<u64> = transcript.entries.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [1, 3, 4]);
        assert!(matches!(
            &transcript.entries[2].item,
            TranscriptItem::HumanMessage {
                delivery: MessageDelivery::NextTurn,
                delivered: false,
                ..
            }
        ));
    }

    #[test]
    fn message_body_sends_images_in_base64() {
        let body = message_body(&OutgoingMessage {
            text: "Look".into(),
            images: vec![ImageAttachment {
                name: "image-1.png".into(),
                media_type: "image/png".into(),
                bytes: b"abc".to_vec(),
            }],
        });
        assert_eq!(
            body,
            json!({ "text": "Look", "images": [{ "media_type": "image/png", "data": "YWJj" }] })
        );
    }

    #[test]
    fn a_new_chat_sends_only_what_was_chosen() {
        assert_eq!(new_chat_body(&NewChat::default()), json!({}));
        let chosen = NewChat {
            agent: Some("dev".into()),
            harness: Some("codex".into()),
            model: Some("  gpt-5 ".into()),
        };
        assert_eq!(
            new_chat_body(&chosen),
            json!({"agent": "dev", "harness": "codex", "model": "gpt-5"})
        );
        let blank = NewChat {
            model: Some(" ".into()),
            ..NewChat::default()
        };
        assert_eq!(new_chat_body(&blank), json!({}));
    }

    #[test]
    fn chats_are_named_by_their_harness_and_read_with_their_entries() {
        let now = ts("2026-05-01T10:30:00Z");
        let detail: ApiChatDetail = serde_json::from_value(json!({
            "id": "c1", "project": "demo", "harness": "claude", "model": "opus", "agent": "chat",
            "title": null, "created_at": "2026-05-01T10:00:00Z",
            "last_activity": "2026-05-01T10:20:00Z", "messages": 1, "live": null,
            "home": "C:/home/demo",
            "entries": [{ "seq": 1, "ts": "2026-05-01T10:20:00Z", "kind": "agent_message", "text": "Hi" }]
        }))
        .unwrap();
        let detail = chat_detail(detail, now);
        assert_eq!(detail.summary.title, "");
        assert_eq!(detail.summary.agent, "claude · opus");
        assert_eq!(detail.summary.agent_def, "chat");
        assert_eq!(detail.summary.minutes_ago, 10);
        assert_eq!(detail.home, "C:/home/demo");
        assert_eq!(detail.entries.len(), 1);
        assert_eq!(detail.live, None);
        assert_eq!(harness_label("codex", None), "codex");
    }

    #[test]
    fn a_verdict_artifact_becomes_a_verdict_with_its_criteria() {
        let v = parse_verdict(
            r#"{"verdict":"changes_requested","agent":"rev","points":["no test"],
                "criteria":[{"criterion":"A","met":true,"comment":""},
                            {"criterion":"B","met":false,"comment":"broken"}]}"#,
        )
        .unwrap();
        assert_eq!(v.kind, VerdictKind::ChangesRequested);
        assert_eq!(v.agent, "rev");
        assert_eq!(v.points, vec!["no test"]);
        assert_eq!(v.criteria[0].proof, Proof::VerifiedBy("rev".into()));
        assert_eq!(v.criteria[0].comment, None);
        assert_eq!(v.criteria[1].proof, Proof::NotMet("rev".into()));
        assert_eq!(v.criteria[1].comment.as_deref(), Some("broken"));
        // Anything else is no verdict: nothing is invented.
        assert!(parse_verdict("not json").is_none());
        assert!(parse_verdict(r#"{"verdict":"maybe"}"#).is_none());
    }

    #[test]
    fn the_latest_verdict_artifact_is_found_in_a_scope_too() {
        let art = |name: &str| ApiArtifact {
            step: StepId::from("s"),
            name: name.into(),
        };
        assert_eq!(verdict_artifact(&[art("summary.md")]), None);
        assert_eq!(
            verdict_artifact(&[art("verdict"), art("sub/verdict")]).as_deref(),
            Some("sub/verdict")
        );
    }

    #[test]
    fn proposals_are_answered_on_their_own_routes() {
        let id = RequestId::from("p1");
        let edits = ProposalEdits {
            title: "T".into(),
            description: "D".into(),
            criteria: vec!["c".into()],
        };
        let (path, body) = proposal_call(&id, &Answer::AcceptProposal(edits)).unwrap();
        assert_eq!(path, "/proposals/p1/accept");
        assert_eq!(
            body,
            json!({"title": "T", "description": "D", "success_criteria": ["c"]})
        );
        let (path, _) = proposal_call(&id, &Answer::DismissProposal).unwrap();
        assert_eq!(path, "/proposals/p1/dismiss");
        assert!(proposal_call(&id, &Answer::Approve).is_none());
    }

    #[test]
    fn the_inbox_lists_proposals_with_task_and_project_names() {
        let inbox: ApiInbox = serde_json::from_str(
            r#"{"items": [], "proposals": [{
                "id": "p1", "project": "demo", "execution": "e1",
                "proposal": {"title": "Add charts", "description": "", "success_criteria": ["x"],
                             "proposed_by": "dev", "step": "impl"},
                "proposed_at": "2026-01-01T10:00:00Z",
                "task": "t1", "task_title": "Parent", "project_name": "Demo app"}]}"#,
        )
        .unwrap();
        let d = proposal_decision(&inbox.proposals[0], ts("2026-01-01T10:05:00Z"));
        assert_eq!(d.project_name, "Demo app");
        assert_eq!(d.task_title, "Parent");
        assert_eq!(d.minutes_ago, 5);
        assert!(matches!(d.body, DecisionBody::TaskProposal { .. }));
    }
}
