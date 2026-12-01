//! The JSON of the service API (`honeypot-service/API.md`) and its mapping onto the screen DTOs.
//!
//! Pure functions only (no I/O), so the mapping is tested without a network. Unknown or missing
//! fields fall back to defaults: a newer service must not break the app.

use std::collections::BTreeMap;

use honeypot_core::{
    EventEnvelope, ExecutionEvent, ExecutionId, ExecutionStatus, ProjectId, RequestId, StepId,
    StepState, TaskId,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;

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
    pub orchestration: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiTask {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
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
    pub git_ref: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiExecution {
    pub id: ExecutionId,
    pub task: TaskId,
    #[serde(default)]
    pub orchestration: String,
    pub status: ExecutionStatus,
    #[serde(default)]
    pub steps: BTreeMap<StepId, ApiStep>,
    #[serde(default)]
    pub pending: Vec<ApiPending>,
    #[serde(default)]
    pub artifacts: Vec<ApiArtifact>,
    #[serde(default)]
    pub checkpoints: Vec<ApiCheckpoint>,
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    #[serde(default)]
    pub updated_at: Option<Timestamp>,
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
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiInbox {
    #[serde(default)]
    pub items: Vec<ApiInboxItem>,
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
    let mut repos: Vec<String> = Vec::new();
    for c in &exec.checkpoints {
        if !repos.contains(&c.repo) {
            repos.push(c.repo.clone());
        }
    }
    ExecutionView {
        id: exec.id.clone(),
        task: exec.task.clone(),
        orchestration: exec.orchestration.clone(),
        status: exec.status,
        // Not in the execution view of the API: the default mode, no branch name.
        mode: WorkMode::Worktree,
        branch: None,
        repos,
        minutes: duration_minutes(exec, now),
        steps,
        current_step: current,
        lanes: Vec::new(),
        checkpoints: exec
            .checkpoints
            .iter()
            .map(|c| Checkpoint {
                id: c.git_ref.clone(),
                label: CheckpointLabel::AfterStep(c.step.clone()),
                minutes_ago: minutes_between(c.created_at, now),
            })
            .collect(),
        artifacts,
        next_decision: None,
        diff_stats: DiffStats::default(),
    }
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
    let status = exec.map(|e| e.status).or(task.status);
    TaskCard {
        id: task.id.clone(),
        project: task.project.clone(),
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
    }
}

/// Header counters, from the statuses of the tasks' latest executions.
pub fn counters(tasks: &[ApiTask]) -> Counters {
    let count = |st: ExecutionStatus| tasks.iter().filter(|t| t.status == Some(st)).count();
    Counters {
        running: count(ExecutionStatus::Running),
        queued: count(ExecutionStatus::Queued),
        // Harness slots are not exposed by the API.
        harnesses: Vec::new(),
    }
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
    for key in ["command", "file_path", "path", "url", "pattern"] {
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
            reason: String::new(),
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
        step: p.step.clone(),
        minutes_ago: minutes_between(p.requested_at, now),
        body,
    }
}

/// JSON body of `POST /inbox/{request}/answer`.
pub fn answer_body(answer: &AnswerRequest) -> ClientResult<Value> {
    let comment = answer.comment.clone().filter(|c| !c.trim().is_empty());
    Ok(match &answer.answer {
        Answer::Allow(PermissionScope::Once) => json!({ "decision": "allow_once" }),
        Answer::Allow(PermissionScope::Project | PermissionScope::Agent) => {
            json!({ "decision": "allow_always" })
        }
        Answer::Deny => json!({ "decision": "deny" }),
        Answer::Reply(text) => json!({ "kind": "reply", "text": text }),
        Answer::Approve => json!({ "kind": "approve", "comment": comment }),
        Answer::RequestChanges | Answer::Reject => {
            json!({ "kind": "reject", "feedback": comment.unwrap_or_default() })
        }
        Answer::Retry => json!({ "kind": "retry" }),
        Answer::Skip => json!({ "kind": "skip" }),
        Answer::Abort => json!({ "kind": "abort" }),
        Answer::PauseTask => return Err(ClientError::NotSupported("pause")),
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

fn snake<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// One log line for a journal event; `None` for events the log does not show.
pub fn log_entry(envelope: &EventEnvelope<ExecutionEvent>) -> Option<LogEntry> {
    let time = clock(envelope.ts);
    let (kind, text) = match &envelope.event {
        ExecutionEvent::ToolCall {
            agent, tool, input, ..
        } => {
            let summary = input_summary(Some(input));
            let text = if summary.is_empty() {
                format!("{agent} · {tool}")
            } else {
                format!("{agent} · {tool}  {summary}")
            };
            (tool_kind(tool), text)
        }
        ExecutionEvent::AgentMessage { agent, text, .. } => {
            (LogKind::Message, format!("{agent} · {}", first_line(text)))
        }
        ExecutionEvent::StepStateChanged {
            step,
            state,
            reason,
        } => {
            let mut text = format!("{step} → {}", snake(state));
            if let Some(reason) = reason.as_deref().filter(|r| !r.is_empty()) {
                text.push_str(&format!(" ({reason})"));
            }
            (LogKind::Event, text)
        }
        ExecutionEvent::StatusChanged { status, reason } => {
            let mut text = format!("→ {}", snake(status));
            if let Some(reason) = reason.as_deref().filter(|r| !r.is_empty()) {
                text.push_str(&format!(" ({reason})"));
            }
            (LogKind::Event, text)
        }
        ExecutionEvent::ArtifactWritten { step, name } => {
            (LogKind::Write, format!("{step} · {name}"))
        }
        ExecutionEvent::Checkpoint { step, repo, .. } => {
            (LogKind::Event, format!("{step} · checkpoint {repo}"))
        }
        ExecutionEvent::PermissionRequested {
            agent, tool, input, ..
        } => (
            LogKind::Event,
            format!("{agent} ? {tool}  {}", input_summary(Some(input))),
        ),
        ExecutionEvent::HumanRequested { step, prompt, .. } => {
            (LogKind::Event, format!("{step} ? {}", first_line(prompt)))
        }
        ExecutionEvent::HumanAnswered { answer, .. } => (LogKind::You, snake_kind(answer)),
        ExecutionEvent::PermissionAnswered { decision, .. } => (LogKind::You, snake(decision)),
        ExecutionEvent::Started { .. } | ExecutionEvent::CheckpointRestored { .. } => {
            return None;
        }
    };
    Some(LogEntry {
        time,
        kind,
        text: text.trim_end().to_owned(),
    })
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
        rules: String::new(),
        harnesses: Vec::new(),
        // The desktop app notifies for every project (see `notify.rs`); no per-project switch
        // exists in the service yet, so the settings screen shows what is applied.
        notify_waiting: true,
        notify_finished: true,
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
                "spec": {"state": "succeeded", "reason": null, "updated_at": "2026-12-01T10:05:00Z"},
                "plan-review": {"state": "waiting_human", "reason": null, "updated_at": "2026-12-01T10:06:00Z"},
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
            "id": id, "project": "demo", "title": format!("Task {id}"), "description": "",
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
        assert_eq!(card.status, Some(ExecutionStatus::WaitingReview));
        assert_eq!((card.steps_done, card.steps_total), (1, 3));
        assert_eq!(card.human_step, Some(1));
        assert_eq!(card.current_step.as_deref(), Some("plan-review"));
        assert_eq!(card.badges, [Badge::BlockedBy(1), Badge::InReviewStep]);
        assert_eq!(card.depends_on_title.as_deref(), Some("Task t0"));
        let counters = counters(&all);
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
                reason: String::new()
            }
        );
        let second = decision(&inbox.items[1], now);
        assert_eq!(second.task_title, "");
        assert!(
            matches!(second.body, DecisionBody::Question { ref text, .. } if text == "Which DB?")
        );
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
            json!({"decision": "allow_always"})
        );
        assert_eq!(
            body(Answer::Reject, Some("redo")).unwrap(),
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
        assert_eq!(
            body(Answer::PauseTask, None),
            Err(ClientError::NotSupported("pause"))
        );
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
        assert_eq!(entry.text, "dev-1 · Bash  cargo test");
        assert_eq!(entry.time.len(), 5);

        let message: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
            "v": 1, "seq": 4, "ts": "2026-12-01T10:00:00Z",
            "event": {"type": "agent_message", "step": "dev", "agent": "dev-1",
                      "text": "Done.\nAll green."}
        }))
        .unwrap();
        let entry = log_entry(&message).unwrap();
        assert_eq!(entry.kind, LogKind::Message);
        assert_eq!(entry.text, "dev-1 · Done.…");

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
}
