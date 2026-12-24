//! What the concierge reads about the tasks: cards, overview, artifacts, journals.

use crate::core::Core;
use honeypot_core::projection::{ExecutionState, PendingKind, TaskRecord};
use honeypot_core::stall::{is_overdue, stall_alerts};
use honeypot_core::{ExecutionId, ExecutionStatus, ProjectId, StateFamily, TaskId};
use honeypot_engine::ConciergeToolError;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

use crate::task_concierge::facts;

use super::{
    ARTIFACT_MAX_BYTES, EXCERPT_CHARS, EXECUTIONS_IN_DIGEST, LOG_DEFAULT_EVENTS, LOG_MAX_EVENTS,
    OVERVIEW_MAX_FINISHED, OVERVIEW_MAX_TASKS, excerpt, head_bytes,
};

fn snake<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn minutes_between(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_second() - from.as_second()).max(0) / 60
}

fn family_rank(family: StateFamily) -> u8 {
    match family {
        StateFamily::YourTurn => 0,
        StateFamily::Problem => 1,
        StateFamily::Runs => 2,
        StateFamily::Waiting => 3,
        StateFamily::Done => 4,
    }
}

/// What stands for the project of a task that has none.
const NO_PROJECT: &str = "-";

fn project_key(record: &TaskRecord) -> &str {
    record.main_project().map_or(NO_PROJECT, |p| p.as_str())
}

/// How much a card says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    /// One of many.
    Overview,
    /// The only one: what was seen of each agent too.
    Agents,
}

/// The card of one task: where it stands, what waits, what is stuck.
fn task_card(core: &Core, task: &TaskId, now: Timestamp, detail: Detail) -> Value {
    let board = core.board();
    let Some(record) = board.tasks.get(task) else {
        return Value::Null;
    };
    let project = project_key(record);
    let (leading, status) = record.leading_execution(|e| core.exec_status(e)).unzip();
    let state = leading.and_then(|e| core.exec_state(e));
    let runs = leading.map_or_else(Vec::new, |e| record.runs_below(e));
    // The run that leads the task, then those its agents started and those beside it.
    let others = record
        .executions
        .iter()
        .map(|run| &run.execution)
        .filter(|id| Some(*id) != leading)
        .filter_map(|id| Some((id, core.exec_state(id)?)))
        .filter(|(id, st)| {
            let below = runs.iter().any(|run| run.execution == **id);
            crate::api::is_active(st.status()) || (below && !st.is_finished())
        });
    let active: Vec<(&ExecutionId, ExecutionState)> = leading
        .zip(state.clone())
        .into_iter()
        .chain(others)
        .collect();
    let family = if record.is_closed() {
        StateFamily::Done
    } else {
        StateFamily::of_execution(status)
    };
    let last_activity = active.iter().filter_map(|(_, st)| st.updated_at).max();
    let stall = core.stall_settings();
    let pending: Vec<Value> = active
        .iter()
        .flat_map(|(_, st)| st.pending.values())
        .map(|p| {
            let kind = match &p.kind {
                PendingKind::Human { kind, .. } => snake(kind),
                PendingKind::Permission { .. } => "permission".to_owned(),
            };
            json!({
                "kind": kind,
                "step": p.step,
                "waiting_minutes": minutes_between(p.requested_at, now),
                "overdue": stall.enabled && is_overdue(p.requested_at, now, stall.human_wait_hours),
            })
        })
        .collect();
    let mut alerts: Vec<Value> = Vec::new();
    if let Some(thresholds) = stall.thresholds() {
        for (id, st) in active.iter().filter(|(_, st)| !st.is_finished()) {
            for a in stall_alerts(id, st, now, &thresholds) {
                if board.alert_dismissed(id, &a.id) {
                    continue;
                }
                alerts.push(json!({
                    "rule": a.rule,
                    "step": a.step,
                    "agent": a.agent,
                    "since_minutes": minutes_between(a.since, now),
                    "details": a.details,
                }));
            }
        }
    }
    let mut agents: Vec<Value> = Vec::new();
    for (id, st) in &active {
        let live = st.agents.values().filter(|a| a.status.is_live()).count();
        if live == 0 || st.is_finished() {
            continue;
        }
        let mut run = json!({ "execution": id, "live": live });
        if detail == Detail::Agents {
            let (seen, more) = facts::seen(st, now);
            run["seen"] = json!(seen);
            run["not_shown"] = json!(more);
        }
        agents.push(run);
    }
    let (loop_turns, last_error) = state.as_ref().map_or((None, None), loop_and_error);
    json!({
        "project": project,
        "project_name": record.main_project().and_then(|p| core.project_name(p)),
        "task": task,
        "title": excerpt(&record.title, 120),
        "link": format!("task:{project}/{task}"),
        "family": family,
        "status": status,
        "execution": leading,
        "step": state.as_ref().map(crate::api::steps_brief),
        "progress": crate::api::task_progress(core, task, record),
        "documents": core.task(task).ok().map(|t| {
            let (count, items, _) = t.documents_summary();
            json!({ "count": count, "items": items })
        }),
        "minutes_since_activity": last_activity.map(|t| minutes_between(t, now)),
        "pending_decisions": pending,
        "stall_alerts": alerts,
        "agents": agents,
        "loop_turns": loop_turns,
        "last_error": last_error,
        "summary_path": leading.and_then(|e| crate::api::summary_path(core, e)),
        "runs_of_agents": runs.len(),
    })
}

/// The turn of the loop running now, and the last error seen (repeated tool errors or the
/// reason of a failure).
fn loop_and_error(st: &ExecutionState) -> (Option<u32>, Option<String>) {
    let turns = st.step_runs.values().filter_map(|r| r.iteration).max();
    let error = st
        .step_runs
        .values()
        .flat_map(|r| r.errors.iter())
        .max_by_key(|e| e.first_seq)
        .map(|e| excerpt(&e.excerpt, EXCERPT_CHARS))
        .or_else(|| {
            (st.status() == ExecutionStatus::Failed)
                .then(|| {
                    st.status_reason
                        .as_deref()
                        .map(|r| excerpt(r, EXCERPT_CHARS))
                })
                .flatten()
        });
    (turns, error)
}

/// `overview`: the open tasks by urgency, what finished since `since`, the quotas.
pub(super) fn overview(core: &Core, since: Timestamp) -> Value {
    let now = core.now();
    let mut open: Vec<(u8, usize, Timestamp, Value)> = Vec::new();
    let mut finished: Vec<(Timestamp, Value)> = Vec::new();
    let board = core.board();
    {
        for (task, record) in &board.tasks {
            let project = project_key(record);
            // No run of the task works any more, and the last one finished since the last digest.
            if let Some((exec, _)) = record.leading_execution(|e| core.exec_status(e))
                && let Some(st) = core.exec_state(exec)
                && st.is_finished()
                && let Some(at) = st.updated_at.filter(|at| *at >= since)
            {
                finished.push((
                    at,
                    json!({
                        "project": project,
                        "task": task,
                        "title": excerpt(&record.title, 120),
                        "link": format!("task:{project}/{task}"),
                        "execution": exec,
                        "status": st.status(),
                        "minutes_ago": minutes_between(at, now),
                    }),
                ));
            }
            if record.is_closed() {
                continue;
            }
            let card = task_card(core, task, now, Detail::Overview);
            let family: StateFamily =
                serde_json::from_value(card["family"].clone()).unwrap_or(StateFamily::Waiting);
            if family == StateFamily::Done {
                continue;
            }
            let alerts = card["stall_alerts"].as_array().map_or(0, Vec::len)
                + card["pending_decisions"].as_array().map_or(0, Vec::len);
            open.push((
                family_rank(family),
                usize::MAX - alerts,
                record.updated_at,
                card,
            ));
        }
    }
    open.sort_by_key(|a| (a.0, a.1, a.2));
    finished.sort_by_key(|f| std::cmp::Reverse(f.0));
    let truncated = open.len() > OVERVIEW_MAX_TASKS || finished.len() > OVERVIEW_MAX_FINISHED;
    let quotas: Vec<Value> = core
        .engine
        .scheduler()
        .inspect(|s| s.quota_usage())
        .into_iter()
        .map(|u| {
            json!({
                "harness": u.quota.harness,
                "account": u.quota.account,
                "paused": u.paused,
                "running": u.running,
                "queued": u.queued,
            })
        })
        .collect();
    json!({
        "now": now,
        "since": since,
        "open_tasks": open.into_iter().take(OVERVIEW_MAX_TASKS).map(|o| o.3).collect::<Vec<_>>(),
        "finished_since": finished.into_iter().take(OVERVIEW_MAX_FINISHED).map(|f| f.1).collect::<Vec<_>>(),
        "quotas": quotas,
        "truncated": truncated,
    })
}

/// `task_digest`: the card of one task, with its description, its recent executions, its
/// artifacts and the runs its agents started.
pub(super) fn task_digest(
    core: &Core,
    project: &str,
    task: &str,
) -> Result<Value, ConciergeToolError> {
    let task = TaskId::from(task);
    let board = if project == NO_PROJECT {
        core.board()
    } else {
        core.project_board(&ProjectId::from(project))
            .map_err(|_| ConciergeToolError::NotFound(format!("project {project}")))?
    };
    let record = board
        .tasks
        .get(&task)
        .ok_or_else(|| ConciergeToolError::NotFound(format!("task {project}/{task}")))?;
    let now = core.now();
    let mut card = task_card(core, &task, now, Detail::Agents);
    let executions: Vec<Value> = record
        .executions
        .iter()
        .rev()
        .take(EXECUTIONS_IN_DIGEST)
        .map(|e| {
            let st = core.exec_state(&e.execution);
            json!({
                "execution": e.execution,
                "orchestration": e.orchestration,
                "status": st.as_ref().map(ExecutionState::status),
                "started_by": e.origin.as_ref().map(|o| json!({
                    "agent": o.agent,
                    "title": excerpt(&o.title, 120),
                })),
                "created_minutes_ago": minutes_between(e.created_at, now),
            })
        })
        .collect();
    let artifacts: Vec<String> = record
        .leading_execution(|e| core.exec_status(e))
        .and_then(|(e, _)| core.exec_state(e))
        .map(|st| {
            let mut names: Vec<String> = st.artifacts.iter().map(|a| a.name.clone()).collect();
            names.sort();
            names.dedup();
            names.truncate(30);
            names
        })
        .unwrap_or_default();
    if let Some(map) = card.as_object_mut() {
        map.insert(
            "description".into(),
            json!(excerpt(&record.description, 1000)),
        );
        map.insert(
            "success_criteria".into(),
            json!(
                record
                    .success_criteria
                    .iter()
                    .take(10)
                    .map(|c| excerpt(c, 200))
                    .collect::<Vec<_>>()
            ),
        );
        map.insert("executions".into(), json!(executions));
        map.insert("artifacts".into(), json!(artifacts));
    }
    Ok(card)
}

/// An execution the service knows.
fn exec_of(
    core: &Core,
    execution: &str,
) -> Result<(crate::core::ExecRef, ExecutionId), ConciergeToolError> {
    let id = ExecutionId::from(execution);
    let exec = core
        .exec_ref(&id)
        .ok_or_else(|| ConciergeToolError::NotFound(format!("execution {execution}")))?;
    Ok((exec, id))
}

/// A relative path with plain components only.
pub(super) fn safe_relative(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    (!name.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_))))
        .then(|| path.to_path_buf())
}

pub(super) fn read_artifact(
    core: &Core,
    execution: &str,
    name: &str,
) -> Result<Value, ConciergeToolError> {
    let (exec, id) = exec_of(core, execution)?;
    let relative = safe_relative(name)
        .ok_or_else(|| ConciergeToolError::Invalid(format!("bad artifact name {name}")))?;
    let path = exec.folder.run_artifacts(&id).join(relative);
    let bytes = std::fs::read(&path)
        .map_err(|_| ConciergeToolError::NotFound(format!("artifact {name} of {execution}")))?;
    let text = String::from_utf8_lossy(&bytes);
    let (head, truncated) = head_bytes(&text, ARTIFACT_MAX_BYTES);
    Ok(json!({
        "execution": execution,
        "name": name,
        "content": head,
        "truncated": truncated,
        "size": bytes.len(),
    }))
}

pub(crate) fn read_log_excerpt(
    core: &Core,
    execution: &str,
    last_n: Option<u32>,
) -> Result<Value, ConciergeToolError> {
    let (exec, id) = exec_of(core, execution)?;
    let n = last_n
        .unwrap_or(LOG_DEFAULT_EVENTS)
        .clamp(1, LOG_MAX_EVENTS) as usize;
    let path = exec.folder.run_events(&id);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| ConciergeToolError::NotFound(format!("journal of {execution}")))?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(n);
    let events: Vec<String> = lines[start..]
        .iter()
        .map(|line| {
            let value: Value = serde_json::from_str(line).unwrap_or(Value::Null);
            let event = &value["event"];
            let kind = event["type"].as_str().unwrap_or("?");
            let ts = value["ts"].as_str().unwrap_or("");
            let mut body = event.clone();
            if let Some(map) = body.as_object_mut() {
                map.remove("type");
            }
            excerpt(&format!("{ts} {kind} {body}"), EXCERPT_CHARS)
        })
        .collect();
    Ok(json!({
        "execution": execution,
        "events": events,
        "total": lines.len(),
    }))
}
