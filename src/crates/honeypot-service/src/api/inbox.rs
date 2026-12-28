//! The inbox: everything that waits for a human, across executions (spec §8, §13).
//!
//! Questions, review gates, loops at their maximum, step failures and permission
//! requests come from the live executions; task proposals from the agents
//! (`propose_task`) are journaled in their project until accepted or dismissed.
//!
//! Stall alerts (spec §17, "Règles de blocage") are computed from the live executions at
//! each read (`honeypot_core::stall`); a dismissal is journaled in the execution's project.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;
use std::time::Duration;

use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::{ExecutionState, PendingKind, PendingRequest};
use honeypot_core::stall::{StallDetails, StallRule, dismissal, is_overdue, standing_alerts};
use honeypot_core::{
    ExecutionId, HumanAnswer, HumanRequestKind, PermissionDecision, ProjectId, RequestId, StepId,
    TaskEvent, TaskId,
};
use honeypot_engine::tools::VerdictRecord;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::review::Words;
use super::review::decision::{self, Decided};
use super::review::delivery;
use super::runs::{OriginView, is_last_step};
use super::{ApiJson, answered, documents, execution_id, verdict};
use crate::AppState;
use crate::core::{Core, Frame, NewTask, StoredProposal};
use crate::error::{ApiError, ApiResult};
use crate::task_concierge;

#[derive(Serialize)]
pub struct PendingView {
    request: RequestId,
    step: StepId,
    /// `review`, `question`, `ask_human`, `loop_max`, `step_failure` or `permission`.
    kind: String,
    prompt: Option<String>,
    /// Answers the agent suggests (`ask_human`).
    options: Vec<String>,
    /// The files a gate shows that nobody wrote.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
    /// The agent that asks; `null` when the run itself asks (gate, failure).
    agent: Option<String>,
    tool: Option<String>,
    input: Option<Value>,
    /// A review after which nothing is left to run: approving it finishes the run.
    last_step: bool,
    /// What the reviewer agent said about the work of a review gate (see [`super::verdict`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    verdict: Option<VerdictRecord>,
    /// A review held while an agent works again on what there is to review: not for the human yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    agent_at_work: bool,
    seq: u64,
    requested_at: Timestamp,
}

pub(super) fn snake<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Is it a review gate that ends its run?
pub fn is_final_review(state: &ExecutionState, pending: &PendingRequest) -> bool {
    let review = matches!(
        pending.kind,
        PendingKind::Human {
            kind: HumanRequestKind::Review,
            ..
        }
    );
    review && is_last_step(state, &pending.step)
}

/// `artifacts`: the artifacts folder of the run.
pub fn pending_views(state: &ExecutionState, artifacts: &std::path::Path) -> Vec<PendingView> {
    let mut views: Vec<PendingView> = state
        .pending
        .iter()
        .map(|(request, p)| {
            let mut suggested = Vec::new();
            let mut not_written = Vec::new();
            let (kind, prompt, agent, tool, input) = match &p.kind {
                PendingKind::Human {
                    kind,
                    prompt,
                    agent,
                    options,
                    missing,
                } => {
                    suggested.clone_from(options);
                    not_written.clone_from(missing);
                    (snake(kind), Some(prompt.clone()), agent.clone(), None, None)
                }
                PendingKind::Permission { agent, tool, input } => (
                    "permission".to_owned(),
                    None,
                    Some(agent.clone()),
                    Some(tool.clone()),
                    Some(input.clone()),
                ),
            };
            PendingView {
                last_step: is_final_review(state, p),
                agent_at_work: state.is_held(p),
                verdict: (kind == "review")
                    .then(|| verdict::of_run(state, artifacts))
                    .flatten(),
                request: request.clone(),
                step: p.step.clone(),
                kind,
                prompt,
                options: suggested,
                missing: not_written,
                agent,
                tool,
                input,
                seq: p.seq,
                requested_at: p.requested_at,
            }
        })
        .collect();
    views.sort_by_key(|v| v.seq);
    views
}

#[derive(Serialize)]
struct InboxItem {
    #[serde(flatten)]
    pending: PendingView,
    execution: ExecutionId,
    project: ProjectId,
    task: TaskId,
    task_title: Option<String>,
    project_name: Option<String>,
    /// Set when the execution is a run that an agent started.
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<OriginView>,
    /// Waits for longer than `stall_alerts.human_wait_hours` ("attente humaine longue").
    overdue: bool,
    /// The concierge of the task looks at this question until then. The human may answer
    /// anyway; no need to disturb them before.
    #[serde(skip_serializing_if = "Option::is_none")]
    concierge_until: Option<Timestamp>,
    /// A review of a task that changed no file, says Git: an audit, a question answered.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unchanged: bool,
}

/// A stall alert as the inbox shows it.
#[derive(Serialize)]
pub struct AlertItem {
    id: String,
    rule: StallRule,
    execution: ExecutionId,
    project: ProjectId,
    task: TaskId,
    task_title: Option<String>,
    project_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<OriginView>,
    step: Option<StepId>,
    agent: Option<String>,
    since: Timestamp,
    details: StallDetails,
}

fn origin_of(core: &Core, task: &TaskId, execution: &ExecutionId) -> Option<OriginView> {
    let board = core.board();
    let run = board.tasks.get(task)?.execution(execution)?;
    run.origin.as_ref().map(OriginView::from)
}

/// The stall alerts of the live executions that the human did not dismiss; none when the
/// alerts are turned off.
pub fn alert_items(core: &Core) -> Vec<AlertItem> {
    let Some(thresholds) = core.stall_settings().thresholds() else {
        return Vec::new();
    };
    let now = core.now();
    let mut out = Vec::new();
    for id in core.engine.live_executions() {
        let (Some(exec), Some(st)) = (core.exec_ref(&id), core.engine.state(&id)) else {
            continue;
        };
        let project = core.project_board(&exec.project).ok();
        let dismissed = project.as_ref().and_then(|p| p.dismissed_alerts.get(&id));
        let alerts = standing_alerts(&id, &st, now, &thresholds, dismissed);
        if alerts.is_empty() {
            continue;
        }
        let task_title = project
            .as_ref()
            .and_then(|p| p.tasks.get(&exec.task).map(|t| t.title.clone()));
        let origin = origin_of(core, &exec.task, &id);
        for alert in alerts {
            out.push(AlertItem {
                id: alert.id,
                rule: alert.rule,
                execution: id.clone(),
                project: exec.project.clone(),
                task: exec.task.clone(),
                task_title: task_title.clone(),
                project_name: core.project_name(&exec.project),
                origin: origin.clone(),
                step: alert.step,
                agent: alert.agent,
                since: alert.since,
                details: alert.details,
            });
        }
    }
    out.sort_by(|a, b| a.since.cmp(&b.since).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Blocked agents come first (a permission or a question holds a live agent), then the
/// gates; each group by age.
fn priority(kind: &str) -> u8 {
    match kind {
        "permission" | "question" | "ask_human" => 0,
        _ => 1,
    }
}

/// A task proposal with the names the inbox shows (the task of the proposing execution).
#[derive(Serialize)]
struct ProposalItem {
    #[serde(flatten)]
    stored: StoredProposal,
    task_title: Option<String>,
    project_name: Option<String>,
}

fn proposal_items(core: &Core) -> Vec<ProposalItem> {
    let catalog = core.catalog();
    core.proposals()
        .into_iter()
        .map(|stored| {
            let task_title = core
                .board()
                .tasks
                .get(&stored.task)
                .map(|r| r.title.clone());
            let project_name = catalog
                .projects
                .get(stored.project.as_str())
                .map(|e| e.config.value.name.clone());
            ProposalItem {
                stored,
                task_title,
                project_name,
            }
        })
        .collect()
}

pub async fn list(State(state): State<AppState>) -> Json<Value> {
    let core = &state.core;
    Json(json!({
        "items": inbox_items(core),
        "alerts": alert_items(core),
        "proposals": proposal_items(core),
    }))
}

fn inbox_items(core: &Arc<Core>) -> Vec<InboxItem> {
    let stall = core.stall_settings();
    let now = core.now();
    let mut items = Vec::new();
    for id in core.engine.open_executions() {
        let (Some(exec), Some(st)) = (core.exec_ref(&id), core.engine.state(&id)) else {
            continue;
        };
        let title = core
            .project_board(&exec.project)
            .ok()
            .and_then(|p| p.tasks.get(&exec.task).map(|t| t.title.clone()));
        let origin = origin_of(core, &exec.task, &id);
        for pending in pending_views(&st, &exec.folder.run_artifacts(&id)) {
            let overdue = stall.enabled
                && !pending.agent_at_work
                && is_overdue(pending.requested_at, now, stall.human_wait_hours);
            let concierge_until = (pending.kind == "ask_human" && pending.agent.is_some())
                .then(|| task_concierge::consider(core, &exec.task, &id, &pending.request))
                .flatten();
            let unchanged = pending.kind == "review"
                && (core.files.of(&exec.task)).is_some_and(|files| files.count == 0);
            items.push(InboxItem {
                overdue,
                unchanged,
                concierge_until,
                origin: origin.clone(),
                pending,
                execution: id.clone(),
                project: exec.project.clone(),
                task: exec.task.clone(),
                task_title: title.clone(),
                project_name: core
                    .catalog()
                    .projects
                    .get(exec.project.as_str())
                    .map(|e| e.config.value.name.clone()),
            });
        }
    }
    items.sort_by_key(|i| (priority(&i.pending.kind), i.pending.requested_at));
    items
}

/// Hides a stall alert until its situation starts again (the dismissal is journaled in the
/// task of the execution).
pub async fn dismiss_alert(
    State(state): State<AppState>,
    Path(alert): Path<String>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let found = alert_items(core)
        .into_iter()
        .find(|a| a.id == alert)
        .ok_or_else(|| ApiError::not_found("unknown_alert", format!("no alert {alert}")))?;
    let alert = match core.stall_settings().thresholds() {
        Some(thresholds) => core
            .read_exec(&found.execution, |state| {
                dismissal(&found.execution, state, &thresholds, &found.id)
            })
            .unwrap_or(found.id),
        None => found.id,
    };
    core.append_task(
        &found.task,
        TaskEvent::StallAlertDismissed {
            execution: found.execution,
            alert,
        },
    )?;
    Ok(StatusCode::NO_CONTENT)
}

/// How often the time-based inbox state (stall alerts, overdue decisions) is checked.
const STALL_CHECK_EVERY: Duration = Duration::from_secs(30);

/// Publishes [`Frame::StallAlertsChanged`] when the alerts or the overdue decisions of the
/// inbox change, so clients refresh even though no journal event came.
pub async fn watch_stall_alerts(core: Arc<Core>) {
    let mut stop = core.subscribe_shutdown();
    let mut tick = tokio::time::interval(STALL_CHECK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last: Option<(Vec<String>, Vec<String>)> = None;
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            _ = tick.tick() => {}
        }
        let items = alert_items(&core);
        let alerts: Vec<String> = items.iter().map(|a| a.id.clone()).collect();
        let overdue: Vec<String> = inbox_items(&core)
            .into_iter()
            .filter(|i| i.overdue)
            .map(|i| i.pending.request.to_string())
            .collect();
        let current = (alerts, overdue);
        // The first check only takes the starting point: clients read the inbox anyway.
        if let Some((known, _)) = &last {
            for alert in items.iter().filter(|a| !known.contains(&a.id)) {
                if let Ok(view) = serde_json::to_value(alert) {
                    task_concierge::stuck(&core, &alert.task, &alert.execution, view);
                }
            }
        }
        if last.as_ref().is_some_and(|l| *l != current) {
            core.publish(Frame::StallAlertsChanged {
                alerts: current.0.clone(),
                overdue: current.1.clone(),
            });
        }
        last = Some(current);
    }
}

/// Answer to a human request (`{"kind": "approve" | "reject" | ...}`, with what the human
/// saw and wrote on a review) or to a
/// permission request (`{"decision": "allow_once" | "allow_always_project" | "allow_always_agent" | "deny"}`,
/// with the `folder` an "always" covers instead of the only file asked).
/// `device`: the paired phone it comes from.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum AnswerBody {
    Human {
        #[serde(flatten)]
        answer: HumanAnswer,
        #[serde(flatten)]
        words: Words,
        #[serde(default)]
        device: Option<DeviceRef>,
    },
    Permission {
        decision: PermissionDecision,
        #[serde(default)]
        folder: Option<String>,
        #[serde(default)]
        device: Option<DeviceRef>,
    },
}

/// Answers apart from the other calls: git looks at the code first, which may take long.
async fn answer_apart(
    core: &Arc<Core>,
    execution: ExecutionId,
    request: &RequestId,
    body: AnswerBody,
) -> ApiResult<Decided> {
    let (core, request) = (Arc::clone(core), request.clone());
    // The follow-up belongs to the accepted answer even if the caller disconnects.
    tokio::spawn(async move {
        let answering = Arc::clone(&core);
        let run = execution.clone();
        let mut decided =
            tokio::task::spawn_blocking(move || answer_in(&answering, &run, &request, body))
                .await
                .map_err(ApiError::internal)??;
        core.wake_task_of(&execution);
        if let Some((message, draft)) = decided.message.take() {
            delivery::after_review(&core, &execution, message).await?;
            if let Some(exec) = core.exec_ref(&execution) {
                draft.sent(&core, &exec.task);
            }
        }
        if decided.message_failed {
            return Err(delivery::unsent(false));
        }
        Ok(decided)
    })
    .await
    .map_err(ApiError::internal)?
}

fn answer_in(
    core: &Core,
    execution: &ExecutionId,
    request: &RequestId,
    body: AnswerBody,
) -> ApiResult<Decided> {
    let state = core.engine.state(execution).ok_or_else(|| {
        ApiError::conflict(
            "not_running",
            format!("execution {execution} is not running"),
        )
    })?;
    let pending = state.pending.get(request).ok_or_else(|| {
        ApiError::not_found("unknown_request", format!("no pending request {request}"))
    })?;
    match (&pending.kind, body) {
        (
            PendingKind::Human {
                kind: HumanRequestKind::Review,
                ..
            },
            AnswerBody::Human {
                answer,
                words,
                device,
            },
        ) => {
            return decision::answer(core, execution, request, answer, words, device);
        }
        (
            PendingKind::Human { .. },
            AnswerBody::Human {
                answer: HumanAnswer::Reply { text },
                words,
                device,
            },
        ) => {
            documents::reply(core, execution, request, text, words.plain(), device)?;
        }
        (
            PendingKind::Human { .. },
            AnswerBody::Human {
                answer,
                words,
                device,
            },
        ) => {
            core.engine
                .answer_gate_from(execution, request, answer, words.plain(), device)?;
        }
        (
            PendingKind::Permission { .. },
            AnswerBody::Permission {
                decision,
                folder,
                device,
            },
        ) => {
            let folder = folder.as_deref();
            core.engine
                .answer_permission_from(execution, request, decision, folder, device)?;
        }
        _ => {
            return Err(ApiError::invalid(
                "wrong_answer_kind",
                format!("request {request} does not take this kind of answer"),
            ));
        }
    }
    Ok(Decided::default())
}

/// `POST /executions/{e}/requests/{r}/answer`: 204, or 200 with what became of the points of the
/// task when an approval did something of them.
pub async fn answer_in_execution(
    State(state): State<AppState>,
    Path((execution, request)): Path<(String, String)>,
    ApiJson(body): ApiJson<AnswerBody>,
) -> ApiResult<Response> {
    let request = RequestId::from(request);
    match answer_apart(&state.core, execution_id(execution), &request, body).await {
        Ok(decided) => Ok(answered_with(decided)),
        Err(refusal) => Err(answered::or_answered(&state.core, &request, refusal).await),
    }
}

fn answered_with(decided: Decided) -> Response {
    match decided.is_empty() {
        true => StatusCode::NO_CONTENT.into_response(),
        false => Json(decided).into_response(),
    }
}

/// Answers a request without knowing its execution.
pub async fn answer(
    State(state): State<AppState>,
    Path(request): Path<String>,
    ApiJson(body): ApiJson<AnswerBody>,
) -> ApiResult<Response> {
    let core = &state.core;
    let request = RequestId::from(request);
    let execution = core.engine.open_executions().into_iter().find(|id| {
        core.engine
            .state(id)
            .is_some_and(|s| s.pending.contains_key(&request))
    });
    let done = match execution {
        Some(execution) => answer_apart(core, execution, &request, body).await,
        None => Err(ApiError::not_found(
            "unknown_request",
            format!("no pending request {request}"),
        )),
    };
    match done {
        Ok(decided) => Ok(answered_with(decided)),
        Err(refusal) => Err(answered::or_answered(core, &request, refusal).await),
    }
}

/// What the human may change before accepting a proposal.
#[derive(Deserialize, Default)]
pub struct AcceptBody {
    title: Option<String>,
    description: Option<String>,
    success_criteria: Option<Vec<String>>,
}

/// Turns a proposal of an agent into a task of its project (the body is optional and
/// carries the edits of the human).
pub async fn accept_proposal(
    State(state): State<AppState>,
    Path(proposal): Path<String>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let core = &state.core;
    let stored = core.find_proposal(&proposal).ok_or_else(|| {
        ApiError::not_found("unknown_proposal", format!("no proposal {proposal}"))
    })?;
    let edits: AcceptBody = if body.is_empty() {
        AcceptBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::invalid("invalid_body", e.to_string()))?
    };
    let title = edits
        .title
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .unwrap_or(stored.proposal.title);
    // The new task has the same links as the one it comes from.
    let (projects, groups) = core.board().tasks.get(&stored.task).map_or_else(
        || (vec![stored.project.clone()], Vec::new()),
        |r| (r.own_projects.clone(), r.groups.clone()),
    );
    let task = core.create_task(NewTask {
        title,
        projects,
        groups,
        description: edits.description.unwrap_or(stored.proposal.description),
        success_criteria: edits
            .success_criteria
            .unwrap_or(stored.proposal.success_criteria),
        ..NewTask::default()
    })?;
    core.append_task(
        &stored.task,
        TaskEvent::TaskProposalResolved {
            proposal: stored.id,
            accepted_as: Some(task.clone()),
        },
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "task": task, "project": stored.project })),
    ))
}

pub async fn dismiss_proposal(
    State(state): State<AppState>,
    Path(proposal): Path<String>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let stored = core.find_proposal(&proposal).ok_or_else(|| {
        ApiError::not_found("unknown_proposal", format!("no proposal {proposal}"))
    })?;
    core.append_task(
        &stored.task,
        TaskEvent::TaskProposalResolved {
            proposal: stored.id,
            accepted_as: None,
        },
    )?;
    Ok(StatusCode::NO_CONTENT)
}
