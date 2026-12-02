//! Workstreams (spec §8, "Chantiers dans d'autres projets"): child tasks linked to a
//! parent task, possibly in another project.
//!
//! The service is the [`WorkstreamHost`] of the engine: it checks what needs the other
//! projects (allowed targets, the per-task limit, keys, approval), journals in the
//! **child** project, routes the questions of the workstream agents (`ask_parent`) to the
//! parent supervisor or to the human, and sends milestone notes to the parent supervisor.
//! The milestone notes are notifications, never the truth: `task_status` reads the
//! journals.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};

use async_trait::async_trait;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_config::ResolvedOrchestration;
use honeypot_core::projection::{ExecutionState, TaskRecord};
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, HumanRequestKind, ProjectEvent,
    ProjectId, QuestionEscalation, RequestId, StateFamily, StepId, StepState, TaskId, TaskParent,
    WorkstreamEnd, WorkstreamStart,
};
use honeypot_engine::TaskSpec;
use honeypot_engine::artifacts::{SUMMARY_MD, TASK_MD};
use honeypot_engine::tools::{AgentStatus, Role, ToolError};
use honeypot_engine::workstreams::{
    ChildRef, DelegateAction, DelegateOutcome, DelegateRequest, ParentInput, ParentRef,
    ProgressView, QuestionView, WorkstreamHost, WorkstreamSummary,
};
use honeypot_engine::{EngineError, WorkspaceMode};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::executions::{StartBody, launch};
use super::tasks::{find_task, is_active};
use super::{ApiJson, project_id, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Input written for a relaunch: the parent's new instructions.
pub const PARENT_FEEDBACK_MD: &str = "parent_feedback.md";

// ---------------------------------------------------------------------------
// Launching a workstream
// ---------------------------------------------------------------------------

/// The execution of the parent task the workstream belongs to: the one that delegated,
/// else the latest one of the parent task.
fn parent_execution(core: &Core, parent: &TaskParent) -> Option<ExecutionId> {
    parent.execution.clone().or_else(|| {
        core.project_state(&parent.project)
            .ok()?
            .tasks
            .get(&parent.task)?
            .latest_execution()
            .cloned()
    })
}

/// Repositories of the parent's workspace (what a workstream gets in its context).
fn parent_repos(core: &Core, parent: &TaskParent) -> Vec<honeypot_core::WorkspaceRepo> {
    parent_execution(core, parent)
        .as_ref()
        .and_then(|e| core.exec_state(&parent.project, e))
        .and_then(|s| s.workspace)
        .map(|w| w.repos)
        .unwrap_or_default()
}

/// The task as the engine runs it. For a workstream: the parent link, the generated
/// context (parent task, its branches and work directories, read-only), the parent's
/// work directories as read-only directories, the parent artifacts it was given, and
/// the parent's new instructions on a relaunch (`parent_feedback.md`).
pub(crate) fn task_spec(
    core: &Core,
    project: &ProjectId,
    task: &TaskId,
    record: &TaskRecord,
) -> TaskSpec {
    let mut spec = TaskSpec::new(record.title.clone())
        .with_description(record.description.clone())
        .with_criteria(record.success_criteria.clone());
    spec.id = task.clone();
    let Some(parent) = record.parent.clone() else {
        return spec;
    };
    spec.parent = Some(parent.clone());
    let parent_title = core
        .project_state(&parent.project)
        .ok()
        .and_then(|s| s.tasks.get(&parent.task).map(|t| t.title.clone()))
        .unwrap_or_else(|| parent.task.to_string());
    let parent_project = core
        .project_name(&parent.project)
        .unwrap_or_else(|| parent.project.to_string());
    let parent_exec = parent_execution(core, &parent);
    let repos = parent_repos(core, &parent);

    let mut context = format!(
        "This task is a workstream of the task \"{parent_title}\" of the project \
         \"{parent_project}\".\n"
    );
    if !repos.is_empty() {
        context.push_str(
            "\nThe parent works in these repositories. Read them if you need to, never \
             write there (they are read-only for you):\n",
        );
        for repo in &repos {
            let branch = repo.branch.as_deref().unwrap_or("(current branch)");
            context.push_str(&format!(
                "- {}: branch `{branch}`, directory `{}`\n",
                repo.name,
                repo.workdir.display()
            ));
        }
    }
    context.push_str(
        "\nUse `report_progress` for short progress notes to the parent, and `ask_parent` \
         for technical questions about the parent's work.\n",
    );
    spec.context = Some(context);
    spec.read_only_dirs = repos.iter().map(|r| r.workdir.clone()).collect();

    if let Some(exec) = &parent_exec {
        let dir = core.layout.execution_artifacts(&parent.project, exec);
        for name in &parent.inputs {
            let path = dir.join(name);
            if path.is_file() {
                spec.inputs.push(ParentInput {
                    name: name.clone(),
                    path,
                });
            } else {
                tracing::warn!(task = %task, input = %name, "a parent input is gone");
            }
        }
    }
    if let Some(feedback) = record
        .launch_request
        .as_ref()
        .and_then(|r| r.feedback.as_deref())
    {
        let dir = core
            .layout
            .project_dir(project)
            .join("workstreams")
            .join(task.as_str());
        let path = dir.join(PARENT_FEEDBACK_MD);
        match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, feedback)) {
            Ok(()) => spec.inputs.push(ParentInput {
                name: PARENT_FEEDBACK_MD.to_owned(),
                path,
            }),
            Err(e) => tracing::warn!(task = %task, error = %e, "cannot write the parent feedback"),
        }
    }
    spec
}

/// The orchestration a launch uses: the one asked, else the one requested, else the
/// project's `default_orchestration`.
fn launch_orchestration(
    core: &Core,
    project: &ProjectId,
    record: &TaskRecord,
    asked: Option<String>,
) -> Option<String> {
    asked
        .or_else(|| {
            record
                .launch_request
                .as_ref()
                .and_then(|r| r.orchestration.clone())
        })
        .or_else(|| {
            core.catalog()
                .projects
                .get(project.as_str())
                .and_then(|e| e.config.value.default_orchestration.clone())
        })
}

/// Approves the pending launch of a workstream: starts its execution.
pub(crate) async fn approve_launch(
    core: &Arc<Core>,
    project: &ProjectId,
    task: &TaskId,
    orchestration: Option<String>,
    mode: Option<WorkspaceMode>,
    repos: Option<Vec<String>>,
) -> ApiResult<ExecutionId> {
    let pstate = core.project_state(project)?;
    let record = find_task(&pstate, task)?;
    if record.launch_request.is_none() {
        return Err(ApiError::conflict(
            "no_launch_request",
            "no launch of this task waits for approval",
        ));
    }
    let orchestration =
        launch_orchestration(core, project, record, orchestration).ok_or_else(|| {
            ApiError::invalid(
                "orchestration_required",
                "no orchestration was proposed and the project has no default_orchestration",
            )
        })?;
    let (id, _, _) = launch(
        Arc::clone(core),
        project.clone(),
        task.clone(),
        StartBody::new(orchestration, mode, repos),
    )
    .await?;
    core.append_project(
        project,
        ProjectEvent::WorkstreamLaunchResolved {
            task: task.clone(),
            execution: Some(id.clone()),
            reason: None,
        },
    )?;
    if let Some(parent) = &record.parent {
        notify_parent(
            core,
            parent,
            &format!(
                "Workstream {} (project {project}) was launched: execution {id}.",
                label(record)
            ),
        );
    }
    Ok(id)
}

/// Asks for the launch of a workstream (journaled in its project, shown in the inbox),
/// and starts it at once when its project has `delegate_auto_launch`. Returns the
/// execution when it started.
async fn request_launch(
    core: &Arc<Core>,
    project: &ProjectId,
    task: &TaskId,
    orchestration: Option<String>,
    feedback: Option<String>,
) -> ApiResult<Option<ExecutionId>> {
    let record = find_task(&core.project_state(project)?, task)?.clone();
    let orchestration = launch_orchestration(core, project, &record, orchestration);
    core.append_project(
        project,
        ProjectEvent::WorkstreamLaunchRequested {
            task: task.clone(),
            orchestration: orchestration.clone(),
            feedback,
        },
    )?;
    let auto = core
        .catalog()
        .projects
        .get(project.as_str())
        .is_some_and(|e| e.config.value.delegate_auto_launch);
    if auto && orchestration.is_some() {
        match approve_launch(core, project, task, None, None, None).await {
            Ok(id) => return Ok(Some(id)),
            Err(e) => {
                tracing::warn!(task = %task, error = %e.message, "auto-launch failed: the launch waits for approval");
            }
        }
    }
    if let Some(parent) = &record.parent {
        notify_parent(
            core,
            parent,
            &format!(
                "Workstream {} (project {project}) waits for the human's approval to launch.",
                label(&record)
            ),
        );
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Summaries
// ---------------------------------------------------------------------------

fn label(record: &TaskRecord) -> String {
    match record.parent.as_ref().and_then(|p| p.key.as_deref()) {
        Some(key) => format!("{key:?} ({})", record.title),
        None => format!("{:?}", record.title),
    }
}

/// URLs of the pull requests a `create_pr` step wrote in its output artifacts.
fn pull_requests(
    core: &Core,
    project: &ProjectId,
    exec: &ExecutionId,
    st: &ExecutionState,
) -> Vec<String> {
    fn outputs(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                if map.get("action").and_then(|a| a.as_str()) == Some("create_pr") {
                    match map.get("output") {
                        Some(serde_json::Value::String(s)) => out.push(s.clone()),
                        Some(serde_json::Value::Array(items)) => {
                            out.extend(items.iter().filter_map(|i| i.as_str().map(str::to_owned)))
                        }
                        _ => {}
                    }
                }
                map.values().for_each(|v| outputs(v, out));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| outputs(v, out)),
            _ => {}
        }
    }
    let mut names = Vec::new();
    outputs(&st.resolved_config, &mut names);
    let dir = core.layout.execution_artifacts(project, exec);
    let mut urls = Vec::new();
    for name in names {
        if let Ok(text) = std::fs::read_to_string(dir.join(&name)) {
            urls.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|l| l.starts_with("http://") || l.starts_with("https://"))
                    .map(str::to_owned),
            );
        }
    }
    urls.sort();
    urls.dedup();
    urls
}

fn unavailable(
    project: &ProjectId,
    task: &TaskId,
    parent: Option<&TaskParent>,
) -> WorkstreamSummary {
    WorkstreamSummary {
        project: project.clone(),
        task: task.clone(),
        key: parent.and_then(|p| p.key.clone()),
        title: task.to_string(),
        start: parent.map(|p| p.start).unwrap_or_default(),
        available: false,
        family: StateFamily::Problem,
        status: None,
        execution: None,
        end: None,
        closed: false,
        launch_pending: false,
        steps_done: 0,
        steps_total: 0,
        current_step: None,
        last_activity: None,
        pending_decisions: 0,
        pull_requests: Vec::new(),
        consumes_parent_branch: false,
        summary_path: None,
        outputs: Vec::new(),
        last_progress: None,
        questions: Vec::new(),
    }
}

/// Where a workstream stands. A project that is no longer added, or a deleted task,
/// gives an unavailable (and final) summary.
pub(crate) fn summary(core: &Core, project: &ProjectId, task: &TaskId) -> WorkstreamSummary {
    let parent = core.parent_of(project, task);
    let Ok(pstate) = core.project_state(project) else {
        return unavailable(project, task, parent.as_ref());
    };
    let Some(record) = pstate.tasks.get(task) else {
        return unavailable(project, task, parent.as_ref());
    };
    let execution = record.latest_execution().cloned();
    let state = execution.as_ref().and_then(|e| core.exec_state(project, e));
    let status = state.as_ref().map(ExecutionState::status);
    let launch_pending = record.launch_request.is_some();

    // Steps of the root scope: done, total, the one running now.
    let (mut steps_done, mut steps_total, mut current_step) = (0, 0, None);
    let mut declared_outputs = Vec::new();
    if let Some(st) = &state
        && let Ok(resolved) =
            serde_json::from_value::<ResolvedOrchestration>(st.resolved_config.clone())
    {
        steps_total = resolved.root.steps.len();
        for step in &resolved.root.steps {
            let id = StepId::from(step.id().to_owned());
            match st.steps.get(&id).map(|s| s.state) {
                Some(StepState::Succeeded | StepState::Skipped) => steps_done += 1,
                Some(StepState::Running | StepState::WaitingHuman | StepState::Queued)
                    if current_step.is_none() =>
                {
                    current_step = Some(id.to_string());
                }
                _ => {}
            }
        }
        declared_outputs = resolved.root.outputs.clone();
    }

    // Decisions waiting for the human: the pending requests (questions to the parent
    // only once escalated), and the launch approval.
    let pending_decisions = state.as_ref().map_or(0, |st| {
        st.pending
            .keys()
            .filter(|request| {
                record
                    .questions
                    .iter()
                    .find(|q| &q.request == *request)
                    .is_none_or(|q| q.escalated.is_some())
            })
            .count()
    }) + usize::from(launch_pending);

    let refused = record.launch_refused.is_some();
    let end = if refused {
        Some(WorkstreamEnd::Refused)
    } else {
        status.and_then(WorkstreamEnd::of_execution)
    };
    let closed = record.is_closed();
    let family = if closed || refused {
        StateFamily::Done
    } else if pending_decisions > 0 {
        StateFamily::YourTurn
    } else {
        StateFamily::of_execution(status)
    };

    let (summary_path, outputs, pull_requests) = match (&execution, &state) {
        (Some(exec), Some(st)) => {
            let dir = core.layout.execution_artifacts(project, exec);
            let summary = dir.join(SUMMARY_MD);
            let inputs: Vec<&str> = record
                .parent
                .iter()
                .flat_map(|p| p.inputs.iter().map(String::as_str))
                .collect();
            let outputs: Vec<PathBuf> = declared_outputs
                .iter()
                .filter(|n| {
                    !matches!(n.as_str(), TASK_MD | SUMMARY_MD | PARENT_FEEDBACK_MD)
                        && !inputs.contains(&n.as_str())
                })
                .map(|n| dir.join(n))
                .filter(|p| p.is_file())
                .collect();
            (
                summary.is_file().then_some(summary),
                outputs,
                pull_requests(core, project, exec, st),
            )
        }
        _ => (None, Vec::new(), Vec::new()),
    };

    WorkstreamSummary {
        project: project.clone(),
        task: task.clone(),
        key: record.parent.as_ref().and_then(|p| p.key.clone()),
        title: record.title.clone(),
        start: record.parent.as_ref().map(|p| p.start).unwrap_or_default(),
        available: true,
        family,
        status,
        execution,
        end,
        closed,
        launch_pending,
        steps_done,
        steps_total,
        current_step,
        last_activity: state
            .as_ref()
            .and_then(|s| s.updated_at)
            .into_iter()
            .chain(record.last_progress.as_ref().map(|p| p.at))
            .max(),
        pending_decisions,
        pull_requests,
        consumes_parent_branch: record
            .parent
            .as_ref()
            .is_some_and(|p| !parent_repos(core, p).is_empty()),
        summary_path,
        outputs,
        last_progress: record.last_progress.as_ref().map(|p| ProgressView {
            agent: p.agent.clone(),
            note: p.note.clone(),
            at: p.at,
        }),
        questions: record
            .questions
            .iter()
            .filter(|q| q.is_pending())
            .map(|q| QuestionView {
                id: q.request.clone(),
                agent: q.agent.clone(),
                question: q.question.clone(),
                asked_at: q.asked_at,
                escalated: q.escalated.is_some(),
                answer: q.answer.clone(),
                answered_by: q.answered_by.clone(),
            })
            .collect(),
    }
}

/// The summaries of every workstream of a parent task.
pub(crate) fn summaries(core: &Core, project: &ProjectId, task: &TaskId) -> Vec<WorkstreamSummary> {
    core.workstreams_of(project, task)
        .iter()
        .map(|(p, t)| summary(core, p, t))
        .collect()
}

/// What a supervisor gets when its execution is resumed after a restart (§8, rule 10):
/// the current `task_status` of its workstreams, as `task_status` would answer, so it does
/// not have to ask. `None` when the task has no workstreams.
pub(crate) fn restart_notice(core: &Core, project: &ProjectId, task: &TaskId) -> Option<String> {
    let all = summaries(core, project, task);
    if all.is_empty() {
        return None;
    }
    let json = serde_json::to_string_pretty(&all).ok()?;
    Some(format!(
        "## Workstreams after the restart\n\nThe service restarted while you were working. \
         Here is the current state of your workstreams, as `task_status` reports it (the \
         workstreams kept running or were interrupted on their own; you do not need to ask \
         again before acting on it). Use `wait_task` to wait for those that are not final \
         yet, and answer the pending questions.\n\n```json\n{json}\n```\n"
    ))
}

/// How the workstreams of a task add up, for the task views.
#[derive(Debug, Clone, Serialize)]
pub struct WorkstreamsBrief {
    pub total: usize,
    /// The most urgent family of the workstreams.
    pub family: StateFamily,
    /// How many workstreams in each family.
    pub counts: BTreeMap<StateFamily, usize>,
    /// Workstreams started with the parent (`start: now`) that are not final yet: the
    /// parent is not done before they are (§8).
    pub open_now: usize,
}

pub(crate) fn brief(core: &Core, project: &ProjectId, task: &TaskId) -> Option<WorkstreamsBrief> {
    let all = summaries(core, project, task);
    let family = StateFamily::most_urgent(all.iter().map(|w| w.family))?;
    let mut counts = BTreeMap::new();
    for w in &all {
        *counts.entry(w.family).or_insert(0) += 1;
    }
    Some(WorkstreamsBrief {
        total: all.len(),
        family,
        counts,
        open_now: all
            .iter()
            .filter(|w| w.start == WorkstreamStart::Now && !w.is_final())
            .count(),
    })
}

/// A workstream of the task has an execution in progress.
pub(crate) fn has_active_workstream(core: &Core, project: &ProjectId, task: &TaskId) -> bool {
    core.workstreams_of(project, task).iter().any(|(p, t)| {
        core.project_state(p)
            .ok()
            .and_then(|s| s.tasks.get(t)?.latest_execution().cloned())
            .and_then(|e| core.exec_status(p, &e))
            .is_some_and(is_active)
    })
}

/// Cancels the running executions of the workstreams of a task.
pub(crate) async fn cancel_workstreams(core: &Core, project: &ProjectId, task: &TaskId) {
    for (p, t) in core.workstreams_of(project, task) {
        let latest = core
            .project_state(&p)
            .ok()
            .and_then(|s| s.tasks.get(&t)?.latest_execution().cloned());
        if let Some(exec) = latest
            && core.engine.live_executions().contains(&exec)
            && let Err(e) = core.engine.cancel(&exec).await
        {
            tracing::warn!(execution = %exec, error = %e, "cannot cancel a workstream");
        }
    }
}

// ---------------------------------------------------------------------------
// Notes to the parent supervisor
// ---------------------------------------------------------------------------

/// The live execution of the parent task, and the supervisor to write to (`None` = any
/// supervisor: the delegating one is gone, or the link was made by hand).
fn parent_target(core: &Core, parent: &TaskParent) -> Option<(ExecutionId, Option<String>)> {
    let latest = core
        .project_state(&parent.project)
        .ok()?
        .tasks
        .get(&parent.task)?
        .latest_execution()
        .cloned()?;
    if !core.engine.live_executions().contains(&latest) {
        return None;
    }
    let agent = parent
        .agent
        .clone()
        .filter(|_| parent.execution.as_ref() == Some(&latest));
    Some((latest, agent))
}

/// A supervisor of the parent task is running now.
fn parent_supervisor_running(core: &Core, parent: &TaskParent) -> bool {
    let Some((exec, agent)) = parent_target(core, parent) else {
        return false;
    };
    match agent {
        Some(agent) => core.engine.supervisor_running(&exec, &agent),
        None => core.engine.agents(&exec).iter().any(|a| {
            a.role == Role::Supervisor
                && matches!(a.status, AgentStatus::Queued | AgentStatus::Running)
        }),
    }
}

/// Sends a milestone note to the parent supervisor (`read_messages`). Best effort.
fn notify_parent(core: &Core, parent: &TaskParent, text: &str) -> bool {
    let Some((exec, agent)) = parent_target(core, parent) else {
        return false;
    };
    core.engine
        .deliver_note(&exec, agent.as_deref(), true, "workstreams", text)
        > 0
}

// ---------------------------------------------------------------------------
// Execution events
// ---------------------------------------------------------------------------

/// What the service does with an execution event: tag the parent of a workstream,
/// route `ask_parent` questions, send milestones, start `after_parent` workstreams.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) {
    let Some(exec) = core.exec_ref(execution) else {
        return;
    };
    if let ExecutionEvent::StatusChanged {
        status: ExecutionStatus::Succeeded,
        ..
    } = event
        && !core.workstreams_of(&exec.project, &exec.task).is_empty()
    {
        let core = Arc::clone(core);
        let (project, task) = (exec.project.clone(), exec.task.clone());
        tokio::spawn(async move { start_follow_ups(&core, &project, &task).await });
    }
    let Some(parent) = core.parent_of(&exec.project, &exec.task) else {
        return;
    };
    let cause = match event {
        ExecutionEvent::StatusChanged { .. } => "status_changed",
        ExecutionEvent::StepStateChanged { .. } => "step_state_changed",
        ExecutionEvent::HumanRequested { .. } => "human_requested",
        ExecutionEvent::HumanAnswered { .. } => "human_answered",
        ExecutionEvent::PermissionRequested { .. } => "permission_requested",
        ExecutionEvent::PermissionAnswered { .. } => "permission_answered",
        ExecutionEvent::ArtifactWritten { .. } => "artifact_written",
        ExecutionEvent::RequestsWithdrawn { .. } => "requests_withdrawn",
        _ => return,
    };
    core.workstream_changed(
        &parent,
        &exec.project,
        &exec.task,
        Some(execution.clone()),
        cause.to_owned(),
    );
    let title = core
        .project_state(&exec.project)
        .ok()
        .and_then(|s| s.tasks.get(&exec.task).map(label))
        .unwrap_or_else(|| exec.task.to_string());
    match event {
        ExecutionEvent::HumanRequested {
            request,
            kind: HumanRequestKind::AskParent,
            prompt,
            ..
        } => route_question(
            core,
            &parent,
            &exec.project,
            &exec.task,
            execution,
            request,
            prompt,
        ),
        ExecutionEvent::HumanRequested { prompt, .. } => {
            notify_parent(
                core,
                &parent,
                &format!("Workstream {title} waits for a human decision: {prompt}"),
            );
        }
        ExecutionEvent::PermissionRequested { agent, tool, .. } => {
            notify_parent(
                core,
                &parent,
                &format!("Workstream {title} waits for a human permission ({agent}: {tool})."),
            );
        }
        ExecutionEvent::HumanAnswered { request, answer } => {
            let pending = core
                .project_state(&exec.project)
                .ok()
                .and_then(|s| s.question(request).map(|(_, q)| q.is_pending()))
                .unwrap_or(false);
            if pending {
                // The human answered first (from the inbox).
                let text = match answer {
                    HumanAnswer::Reply { text } => text.clone(),
                    other => format!("{other:?}"),
                };
                let answered = core.append_project(
                    &exec.project,
                    ProjectEvent::WorkstreamQuestionAnswered {
                        task: exec.task.clone(),
                        request: request.clone(),
                        by: None,
                        answer: text,
                    },
                );
                if let Err(e) = answered {
                    tracing::warn!(error = %e.message, "cannot journal a human answer");
                }
            }
        }
        ExecutionEvent::StatusChanged { status, reason } => {
            let what = match status {
                ExecutionStatus::Succeeded => "is done",
                ExecutionStatus::Failed => "failed",
                ExecutionStatus::Cancelled => "was cancelled",
                ExecutionStatus::Interrupted => "was interrupted",
                _ => return,
            };
            let reason = reason
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            notify_parent(
                core,
                &parent,
                &format!(
                    "Workstream {title} {what}{reason}. Call task_status for its summary, \
                     pull requests and outputs."
                ),
            );
        }
        _ => {}
    }
}

/// The parent's own run succeeded: its `after_parent` workstreams are launched (or
/// offered for launch).
async fn start_follow_ups(core: &Arc<Core>, project: &ProjectId, task: &TaskId) {
    for (p, t) in core.workstreams_of(project, task) {
        let Ok(state) = core.project_state(&p) else {
            continue;
        };
        let Some(record) = state.tasks.get(&t) else {
            continue;
        };
        let waiting = record
            .parent
            .as_ref()
            .is_some_and(|x| x.start == WorkstreamStart::AfterParent)
            && record.executions.is_empty()
            && record.launch_request.is_none()
            && record.launch_refused.is_none()
            && !record.is_closed();
        if waiting && let Err(e) = request_launch(core, &p, &t, None, None).await {
            tracing::warn!(task = %t, error = %e.message, "cannot offer a follow-up workstream");
        }
    }
}

/// An `ask_parent` question: journaled in the child project, then to the parent
/// supervisor when one runs (the human after `parent_answer_timeout_minutes`), else
/// straight to the human.
fn route_question(
    core: &Arc<Core>,
    parent: &TaskParent,
    project: &ProjectId,
    task: &TaskId,
    execution: &ExecutionId,
    request: &RequestId,
    question: &str,
) {
    let agent = core
        .engine
        .pending_agent(execution, request)
        .unwrap_or_else(|| "agent".to_owned());
    let asked = core.append_project(
        project,
        ProjectEvent::WorkstreamQuestionAsked {
            task: task.clone(),
            execution: execution.clone(),
            request: request.clone(),
            agent: agent.clone(),
            question: question.to_owned(),
        },
    );
    if let Err(e) = asked {
        tracing::warn!(error = %e.message, "cannot journal a workstream question");
        return;
    }
    let escalate = |reason: QuestionEscalation| {
        let escalated = core.append_project(
            project,
            ProjectEvent::WorkstreamQuestionEscalated {
                task: task.clone(),
                request: request.clone(),
                reason,
                note: None,
            },
        );
        if let Err(e) = escalated {
            tracing::warn!(error = %e.message, "cannot escalate a workstream question");
        }
    };
    if !parent_supervisor_running(core, parent) {
        escalate(QuestionEscalation::NoSupervisor);
        return;
    }
    let title = core
        .project_state(project)
        .ok()
        .and_then(|s| s.tasks.get(task).map(label))
        .unwrap_or_else(|| task.to_string());
    let timeout = core.question_timeout(&parent.project);
    notify_parent(
        core,
        parent,
        &format!(
            "Question {request} from agent {agent} of workstream {title}: {question}\n\
             Answer it with answer_question, or hand it to the human with escalate_question. \
             Without an answer within {} s it goes to the human.",
            timeout.as_secs()
        ),
    );
    arm_question_timeout(core, project, task, request, timeout);
}

/// Hands the question to the human once `delay` passed, if it still waits for the
/// supervisor then.
fn arm_question_timeout(
    core: &Arc<Core>,
    project: &ProjectId,
    task: &TaskId,
    request: &RequestId,
    delay: std::time::Duration,
) {
    let core = Arc::clone(core);
    let (project, task, request) = (project.clone(), task.clone(), request.clone());
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        escalate_on_timeout(&core, &project, &task, &request);
    });
}

fn escalate_on_timeout(core: &Core, project: &ProjectId, task: &TaskId, request: &RequestId) {
    let waiting = core
        .project_state(project)
        .ok()
        .and_then(|s| s.question(request).map(|(_, q)| q.is_for_supervisor()))
        .unwrap_or(false);
    if !waiting {
        return;
    }
    let escalated = core.append_project(
        project,
        ProjectEvent::WorkstreamQuestionEscalated {
            task: task.clone(),
            request: request.clone(),
            reason: QuestionEscalation::Timeout,
            note: None,
        },
    );
    if let Err(e) = escalated {
        tracing::warn!(error = %e.message, "cannot escalate a workstream question");
    }
}

/// Time left before a question asked at `asked_at` goes to the human; `None` when it
/// already ran out.
fn question_delay(
    timeout: std::time::Duration,
    asked_at: jiff::Timestamp,
    now: jiff::Timestamp,
) -> Option<std::time::Duration> {
    let elapsed = u64::try_from(now.as_millisecond() - asked_at.as_millisecond()).unwrap_or(0);
    let timeout = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
    timeout
        .checked_sub(elapsed)
        .filter(|left| *left > 0)
        .map(std::time::Duration::from_millis)
}

/// At start-up: the timers of the questions still waiting for a supervisor are lost with
/// the process. Re-arms them with the time left since the question was asked (from the
/// journal); a question whose time ran out goes to the human at once. Returns the
/// questions handed to the human now. Needs a tokio runtime.
pub(crate) fn rearm_question_timeouts(core: &Arc<Core>) -> usize {
    let now = jiff::Timestamp::now();
    let mut expired = 0;
    for project in core.open_projects() {
        let Ok(state) = core.project_state(&project) else {
            continue;
        };
        for (task, record) in &state.tasks {
            let Some(parent) = &record.parent else {
                continue;
            };
            let timeout = core.question_timeout(&parent.project);
            for q in record.questions.iter().filter(|q| q.is_for_supervisor()) {
                match question_delay(timeout, q.asked_at, now) {
                    None => {
                        escalate_on_timeout(core, &project, task, &q.request);
                        expired += 1;
                    }
                    Some(delay) => arm_question_timeout(core, &project, task, &q.request, delay),
                }
            }
        }
    }
    expired
}

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

/// The service side of the workstream tools.
struct Host {
    core: Weak<Core>,
}

/// Injects the host into the engine (at startup).
pub(crate) fn install(core: &Arc<Core>) {
    core.engine.set_workstream_host(Arc::new(Host {
        core: Arc::downgrade(core),
    }));
    rearm_question_timeouts(core);
}

fn api_to_tool(e: ApiError) -> ToolError {
    match e.status {
        StatusCode::NOT_FOUND => ToolError::not_found(e.message),
        StatusCode::CONFLICT => ToolError::refused(e.message),
        StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => ToolError::invalid(e.message),
        _ => ToolError::new(honeypot_engine::tools::ToolErrorCode::Internal, e.message),
    }
}

/// A workstream of `parent`, by key or task id.
fn find_child(
    core: &Core,
    parent: &ParentRef,
    target: &str,
) -> Result<(ProjectId, TaskId, TaskRecord), ToolError> {
    for (p, t) in core.workstreams_of(&parent.project, &parent.task) {
        let Ok(state) = core.project_state(&p) else {
            continue;
        };
        let Some(record) = state.tasks.get(&t) else {
            continue;
        };
        let key = record.parent.as_ref().and_then(|x| x.key.as_deref());
        if t.as_str() == target || key == Some(target) {
            return Ok((p, t, record.clone()));
        }
    }
    Err(ToolError::not_found(format!(
        "no workstream {target:?} for this task"
    )))
}

/// The question `request` of a workstream of `parent`.
fn find_question(
    core: &Core,
    parent: &ParentRef,
    request: &RequestId,
) -> Result<(ProjectId, TaskId, honeypot_core::projection::RoutedQuestion), ToolError> {
    for (p, _) in core.workstreams_of(&parent.project, &parent.task) {
        let Ok(state) = core.project_state(&p) else {
            continue;
        };
        if let Some((t, q)) = state.question(request) {
            let mine = state
                .tasks
                .get(t)
                .and_then(|r| r.parent.as_ref())
                .is_some_and(|x| x.project == parent.project && x.task == parent.task);
            if mine {
                return Ok((p, t.clone(), q.clone()));
            }
        }
    }
    Err(ToolError::not_found(format!(
        "no question {request} for this task"
    )))
}

/// Delivers `text` to the running agents of a workstream and journals it in its project.
pub(crate) fn send_message(
    core: &Core,
    project: &ProjectId,
    task: &TaskId,
    from: &str,
    text: &str,
) -> ApiResult<ExecutionId> {
    let state = core.project_state(project)?;
    let record = find_task(&state, task)?;
    let running = record
        .latest_execution()
        .filter(|e| core.engine.live_executions().contains(e))
        .cloned();
    let Some(execution) = running else {
        return Err(ApiError::conflict(
            "workstream_not_running",
            "the workstream has no running execution: relaunch it instead",
        ));
    };
    if core
        .engine
        .deliver_note(&execution, None, false, from, text)
        == 0
    {
        return Err(ApiError::conflict(
            "workstream_not_running",
            "no agent of the workstream runs now: relaunch it instead",
        ));
    }
    core.append_project(
        project,
        ProjectEvent::WorkstreamMessageSent {
            task: task.clone(),
            execution: execution.clone(),
            from: from.to_owned(),
            text: text.to_owned(),
        },
    )?;
    Ok(execution)
}

impl Host {
    fn core(&self) -> Result<Arc<Core>, ToolError> {
        self.core
            .upgrade()
            .ok_or_else(|| ToolError::refused("the service is stopping"))
    }
}

#[async_trait]
impl WorkstreamHost for Host {
    async fn delegate(&self, request: DelegateRequest) -> Result<DelegateOutcome, ToolError> {
        let core = self.core()?;
        let catalog = core.catalog();
        let parent = &request.parent;
        let parent_config = catalog
            .projects
            .get(parent.project.as_str())
            .map(|e| e.config.value.clone())
            .ok_or_else(|| ToolError::refused("the parent project left the root folder"))?;
        if !parent_config
            .delegate_to
            .iter()
            .any(|p| p == request.project.as_str())
        {
            return Err(ToolError::refused(format!(
                "project {} is not in delegate_to of project {} (allowed: {})",
                request.project,
                parent.project,
                if parent_config.delegate_to.is_empty() {
                    "none".to_owned()
                } else {
                    parent_config.delegate_to.join(", ")
                }
            )));
        }
        core.project(&request.project).map_err(|_| {
            ToolError::refused(format!(
                "project {} is not added in HoneyPot",
                request.project
            ))
        })?;
        if let Some(name) = &request.orchestration {
            honeypot_config::resolve(&catalog, request.project.as_str(), name)
                .map_err(|e| ToolError::invalid(e.message_in("en")))?;
        }

        // Idempotence: the key is unique per parent task.
        if let Ok((project, task, record)) = find_child(&core, parent, &request.key) {
            if project != request.project {
                return Err(ToolError::refused(format!(
                    "key {:?} is already used by a workstream in project {project}",
                    request.key
                )));
            }
            let running = record
                .latest_execution()
                .and_then(|e| core.exec_status(&project, e))
                .is_some_and(is_active);
            let outcome = |action, execution, pending_approval| DelegateOutcome {
                action,
                project: project.clone(),
                task: task.clone(),
                execution,
                pending_approval,
                start: record.parent.as_ref().map(|p| p.start).unwrap_or_default(),
            };
            if running {
                let text = format!(
                    "New instructions from the parent supervisor ({}):\n\n{}",
                    parent.agent, request.description
                );
                let execution = send_message(&core, &project, &task, &parent.agent, &text)
                    .map_err(api_to_tool)?;
                return Ok(outcome(DelegateAction::MessageSent, Some(execution), false));
            }
            if !request.relaunch || record.launch_request.is_some() {
                return Ok(outcome(
                    DelegateAction::Existing,
                    record.latest_execution().cloned(),
                    record.launch_request.is_some(),
                ));
            }
            let started = request_launch(
                &core,
                &project,
                &task,
                request.orchestration.clone(),
                Some(request.description.clone()),
            )
            .await
            .map_err(api_to_tool)?;
            let pending = started.is_none();
            return Ok(outcome(DelegateAction::Relaunched, started, pending));
        }

        let task = TaskId::new();
        core.append_project(
            &request.project,
            ProjectEvent::TaskCreated {
                task: task.clone(),
                title: request.title.clone(),
                description: request.description.clone(),
                success_criteria: request.success_criteria.clone(),
                ticket_url: None,
                external_content: false,
                parent: Some(TaskParent {
                    project: parent.project.clone(),
                    task: parent.task.clone(),
                    execution: Some(parent.execution.clone()),
                    agent: Some(parent.agent.clone()),
                    key: Some(request.key.clone()),
                    start: request.start,
                    inputs: request.inputs.iter().map(|i| i.name.clone()).collect(),
                }),
            },
        )
        .map_err(api_to_tool)?;
        let (execution, pending_approval) = match request.start {
            WorkstreamStart::Now => {
                let started = request_launch(
                    &core,
                    &request.project,
                    &task,
                    request.orchestration.clone(),
                    None,
                )
                .await
                .map_err(api_to_tool)?;
                let pending = started.is_none();
                (started, pending)
            }
            // Offered once the parent's own run succeeds.
            WorkstreamStart::AfterParent => (None, false),
        };
        Ok(DelegateOutcome {
            action: DelegateAction::Created,
            project: request.project,
            task,
            execution,
            pending_approval,
            start: request.start,
        })
    }

    async fn status(
        &self,
        parent: &ParentRef,
        target: Option<&str>,
    ) -> Result<Vec<WorkstreamSummary>, ToolError> {
        let core = self.core()?;
        match target {
            Some(target) => {
                let (project, task, _) = find_child(&core, parent, target)?;
                Ok(vec![summary(&core, &project, &task)])
            }
            None => Ok(summaries(&core, &parent.project, &parent.task)),
        }
    }

    fn changes(&self) -> watch::Receiver<u64> {
        match self.core.upgrade() {
            Some(core) => core.subscribe_workstream_changes(),
            // The service stops: a receiver whose sender is gone ends the waits.
            None => watch::channel(0).1,
        }
    }

    async fn message(&self, parent: &ParentRef, target: &str, text: &str) -> Result<(), ToolError> {
        let core = self.core()?;
        let (project, task, _) = find_child(&core, parent, target)?;
        send_message(&core, &project, &task, &parent.agent, text).map_err(api_to_tool)?;
        Ok(())
    }

    async fn report_progress(&self, child: &ChildRef, note: &str) -> Result<(), ToolError> {
        let core = self.core()?;
        core.append_project(
            &child.project,
            ProjectEvent::WorkstreamProgressReported {
                task: child.task.clone(),
                execution: child.execution.clone(),
                agent: child.agent.clone(),
                note: note.to_owned(),
            },
        )
        .map_err(api_to_tool)?;
        if let Some(parent) = core.parent_of(&child.project, &child.task) {
            let title = core
                .project_state(&child.project)
                .ok()
                .and_then(|s| s.tasks.get(&child.task).map(label))
                .unwrap_or_else(|| child.task.to_string());
            notify_parent(
                &core,
                &parent,
                &format!("Progress of workstream {title} ({}): {note}", child.agent),
            );
        }
        Ok(())
    }

    async fn answer_question(
        &self,
        parent: &ParentRef,
        question: &RequestId,
        answer: &str,
    ) -> Result<(), ToolError> {
        let core = self.core()?;
        let (project, task, q) = find_question(&core, parent, question)?;
        if !q.is_pending() {
            let by = q.answered_by.as_deref().unwrap_or("the human");
            return Err(ToolError::refused(format!(
                "question {question} was already answered (by {by})"
            )));
        }
        let still_waiting = core
            .engine
            .state(&q.execution)
            .is_some_and(|s| s.pending.contains_key(question));
        if !still_waiting {
            return Err(ToolError::refused(format!(
                "question {question} no longer waits for an answer"
            )));
        }
        core.append_project(
            &project,
            ProjectEvent::WorkstreamQuestionAnswered {
                task,
                request: question.clone(),
                by: Some(parent.agent.clone()),
                answer: answer.to_owned(),
            },
        )
        .map_err(api_to_tool)?;
        core.engine
            .answer_human(
                &q.execution,
                question,
                HumanAnswer::Reply {
                    text: answer.to_owned(),
                },
            )
            .map_err(|e: EngineError| ToolError::from(e))?;
        Ok(())
    }

    async fn escalate_question(
        &self,
        parent: &ParentRef,
        question: &RequestId,
        note: Option<&str>,
    ) -> Result<(), ToolError> {
        let core = self.core()?;
        let (project, task, q) = find_question(&core, parent, question)?;
        if !q.is_for_supervisor() {
            return Err(ToolError::refused(format!(
                "question {question} is already answered or with the human"
            )));
        }
        core.append_project(
            &project,
            ProjectEvent::WorkstreamQuestionEscalated {
                task,
                request: question.clone(),
                reason: QuestionEscalation::Supervisor,
                note: note.map(str::to_owned),
            },
        )
        .map_err(api_to_tool)?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct WorkstreamsView {
    project: ProjectId,
    task: TaskId,
    /// `null` while the task has no workstream.
    brief: Option<WorkstreamsBrief>,
    workstreams: Vec<WorkstreamSummary>,
}

/// `GET /projects/{p}/tasks/{t}/workstreams`.
pub async fn list(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<WorkstreamsView>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    find_task(&core.project_state(&project)?, &task)?;
    Ok(Json(WorkstreamsView {
        brief: brief(core, &project, &task),
        workstreams: summaries(core, &project, &task),
        project,
        task,
    }))
}

#[derive(Deserialize)]
pub struct CreateWorkstream {
    /// Target project (folder name); it must be added.
    project: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    success_criteria: Vec<String>,
    /// Optional idempotence key, unique per parent task.
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    start: WorkstreamStart,
}

/// `POST /projects/{p}/tasks/{t}/workstreams`: the human creates a workstream. It is a
/// task of the target project linked to this one; the human launches it like any task.
pub async fn create(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    ApiJson(body): ApiJson<CreateWorkstream>,
) -> ApiResult<(StatusCode, Json<WorkstreamSummary>)> {
    let core = &state.core;
    let (parent_project, parent_task) = (project_id(project), task_id(task));
    let parent_record = find_task(&core.project_state(&parent_project)?, &parent_task)?.clone();
    if parent_record.parent.is_some() {
        return Err(ApiError::conflict(
            "nested_workstream",
            "this task is itself a workstream: workstreams go one level deep only",
        ));
    }
    let target = project_id(body.project);
    core.project(&target)?;
    if body.title.trim().is_empty() {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    let existing = core.workstreams_of(&parent_project, &parent_task);
    let key = body
        .key
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty());
    if let Some(key) = &key {
        let used = existing.iter().any(|(p, t)| {
            core.parent_of(p, t)
                .is_some_and(|x| x.key.as_deref() == Some(key.as_str()))
        });
        if used {
            return Err(ApiError::conflict(
                "workstream_key_used",
                format!("key {key:?} is already used by a workstream of this task"),
            ));
        }
    }
    let child = TaskId::new();
    let mut parent = TaskParent::manual(parent_project, parent_task);
    parent.key = key;
    parent.start = body.start;
    core.append_project(
        &target,
        ProjectEvent::TaskCreated {
            task: child.clone(),
            title: body.title.trim().to_owned(),
            description: body.description,
            success_criteria: body.success_criteria,
            ticket_url: None,
            external_content: false,
            parent: Some(parent),
        },
    )?;
    Ok((StatusCode::CREATED, Json(summary(core, &target, &child))))
}

#[derive(Deserialize, Default)]
pub struct ApproveBody {
    /// Absent = the proposed one, else the project's `default_orchestration`.
    #[serde(default)]
    orchestration: Option<String>,
    #[serde(default)]
    mode: Option<WorkspaceMode>,
    #[serde(default)]
    repos: Option<Vec<String>>,
}

fn optional_body<T: Default + for<'de> Deserialize<'de>>(body: &[u8]) -> ApiResult<T> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(T::default())
    } else {
        serde_json::from_slice(body).map_err(|e| ApiError::invalid("invalid_body", e.to_string()))
    }
}

/// `POST /projects/{p}/tasks/{t}/launch/approve` (body optional).
pub async fn approve(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<WorkstreamSummary>)> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let body: ApproveBody = optional_body(&body)?;
    approve_launch(
        core,
        &project,
        &task,
        body.orchestration,
        body.mode,
        body.repos,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(summary(core, &project, &task))))
}

#[derive(Deserialize, Default)]
pub struct RefuseBody {
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /projects/{p}/tasks/{t}/launch/refuse` (body optional).
pub async fn refuse(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> ApiResult<Json<WorkstreamSummary>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    let body: RefuseBody = optional_body(&body)?;
    let pstate = core.project_state(&project)?;
    let record = find_task(&pstate, &task)?;
    if record.launch_request.is_none() {
        return Err(ApiError::conflict(
            "no_launch_request",
            "no launch of this task waits for approval",
        ));
    }
    let reason = body.reason.filter(|r| !r.trim().is_empty());
    core.append_project(
        &project,
        ProjectEvent::WorkstreamLaunchResolved {
            task: task.clone(),
            execution: None,
            reason: reason.clone(),
        },
    )?;
    if let Some(parent) = &record.parent {
        let reason = reason.map(|r| format!(": {r}")).unwrap_or_default();
        notify_parent(
            core,
            parent,
            &format!(
                "The human refused to launch workstream {}{reason}.",
                label(record)
            ),
        );
    }
    Ok(Json(summary(core, &project, &task)))
}

#[derive(Deserialize)]
pub struct MessageBody {
    text: String,
}

/// `POST /projects/{p}/tasks/{t}/workstream-message`: the human writes to the running
/// agents of a workstream (to correct an answer, add an instruction).
pub async fn message(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    ApiJson(body): ApiJson<MessageBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    if body.text.trim().is_empty() {
        return Err(ApiError::invalid("empty_text", "the text is empty"));
    }
    if core.parent_of(&project, &task).is_none() {
        return Err(ApiError::conflict(
            "not_a_workstream",
            "this task is not a workstream",
        ));
    }
    let execution = send_message(core, &project, &task, "human", &body.text)?;
    Ok(Json(serde_json::json!({ "execution": execution })))
}

#[derive(Serialize)]
pub struct QuestionItem {
    project: ProjectId,
    task: TaskId,
    task_title: String,
    execution: ExecutionId,
    request: RequestId,
    agent: String,
    question: String,
    asked_at: jiff::Timestamp,
    /// `supervisor`, `timeout` or `no_supervisor`; `null` while with the supervisor.
    escalated: Option<QuestionEscalation>,
    escalation_note: Option<String>,
    answer: Option<String>,
    /// Supervisor agent name; `null` with an answer = the human.
    answered_by: Option<String>,
    answered_at: Option<jiff::Timestamp>,
}

/// `GET /projects/{p}/tasks/{t}/workstream-questions`: every question of the agents of
/// the task's workstreams, oldest first, answered or not.
pub async fn questions(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
) -> ApiResult<Json<Vec<QuestionItem>>> {
    let core = &state.core;
    let (project, task) = (project_id(project), task_id(task));
    find_task(&core.project_state(&project)?, &task)?;
    let mut items = Vec::new();
    for (p, t) in core.workstreams_of(&project, &task) {
        let Some(record) = core
            .project_state(&p)
            .ok()
            .and_then(|s| s.tasks.get(&t).cloned())
        else {
            continue;
        };
        for q in &record.questions {
            items.push(QuestionItem {
                project: p.clone(),
                task: t.clone(),
                task_title: record.title.clone(),
                execution: q.execution.clone(),
                request: q.request.clone(),
                agent: q.agent.clone(),
                question: q.question.clone(),
                asked_at: q.asked_at,
                escalated: q.escalated,
                escalation_note: q.escalation_note.clone(),
                answer: q.answer.clone(),
                answered_by: q.answered_by.clone(),
                answered_at: q.answered_at,
            });
        }
    }
    items.sort_by_key(|i| i.asked_at);
    Ok(Json(items))
}

/// An `ask_parent` request still with the parent supervisor: not in the inbox yet.
pub(crate) fn hidden_from_inbox(core: &Core, project: &ProjectId, request: &RequestId) -> bool {
    core.project_state(project)
        .ok()
        .and_then(|s| s.question(request).map(|(_, q)| q.is_for_supervisor()))
        .unwrap_or(false)
}

/// The parent of a workstream as the inbox and the task views show it.
#[derive(Debug, Clone, Serialize)]
pub struct ParentLink {
    project: ProjectId,
    task: TaskId,
    /// `false` when the parent task (or its project) is gone.
    found: bool,
    title: Option<String>,
    project_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    start: WorkstreamStart,
}

pub(crate) fn parent_link(core: &Core, parent: &TaskParent) -> ParentLink {
    let title = core
        .project_state(&parent.project)
        .ok()
        .and_then(|s| s.tasks.get(&parent.task).map(|t| t.title.clone()));
    ParentLink {
        project: parent.project.clone(),
        task: parent.task.clone(),
        found: title.is_some(),
        title,
        project_name: core.project_name(&parent.project),
        key: parent.key.clone(),
        start: parent.start,
    }
}

/// A launch waiting for the human, for the inbox.
#[derive(Serialize)]
pub struct LaunchItem {
    project: ProjectId,
    project_name: Option<String>,
    task: TaskId,
    title: String,
    /// Proposed orchestration (else the project's default); `null` = to choose.
    orchestration: Option<String>,
    /// The parent's new instructions on a relaunch.
    feedback: Option<String>,
    requested_at: jiff::Timestamp,
    parent: Option<ParentLink>,
}

pub(crate) fn launch_items(core: &Core) -> Vec<LaunchItem> {
    let mut items = Vec::new();
    for project in core.project_ids() {
        let Ok(state) = core.project_state(&project) else {
            continue;
        };
        for (task, record) in &state.tasks {
            let Some(request) = &record.launch_request else {
                continue;
            };
            items.push(LaunchItem {
                project: project.clone(),
                project_name: core.project_name(&project),
                task: task.clone(),
                title: record.title.clone(),
                orchestration: request.orchestration.clone(),
                feedback: request.feedback.clone(),
                requested_at: request.requested_at,
                parent: record.parent.as_ref().map(|p| parent_link(core, p)),
            });
        }
    }
    items.sort_by_key(|i| i.requested_at);
    items
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_question_keeps_the_time_it_has_left() {
        let asked = jiff::Timestamp::from_second(1_000).unwrap();
        let at = |s: i64| jiff::Timestamp::from_second(1_000 + s).unwrap();
        let ten_minutes = Duration::from_secs(600);
        assert_eq!(
            question_delay(ten_minutes, asked, at(0)),
            Some(Duration::from_secs(600))
        );
        assert_eq!(
            question_delay(ten_minutes, asked, at(250)),
            Some(Duration::from_secs(350))
        );
        assert_eq!(question_delay(ten_minutes, asked, at(600)), None);
        assert_eq!(question_delay(ten_minutes, asked, at(9_000)), None);
        // A clock that went back never makes the wait longer than the timeout.
        assert_eq!(
            question_delay(ten_minutes, at(100), asked),
            Some(Duration::from_secs(600))
        );
        assert_eq!(question_delay(Duration::ZERO, asked, asked), None);
    }
}
