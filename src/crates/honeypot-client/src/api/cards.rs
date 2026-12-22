//! Kanban cards, the header counters and the task counts.

use super::*;
use honeypot_core::{ExecutionStatus, ProjectId, StepState};
use jiff::Timestamp;
use serde_json::Value;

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
