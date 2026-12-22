//! An execution: its steps, agents, queue, workspace and checkpoints.

use super::*;
use honeypot_core::{ExecutionStatus, StepId, StepState};
use jiff::Timestamp;
use serde_json::Value;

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

pub(super) fn duration_minutes(exec: &ApiExecution, now: Timestamp) -> u32 {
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
pub(super) fn workspace(exec: &ApiExecution) -> (WorkMode, Option<String>, Vec<String>) {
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
