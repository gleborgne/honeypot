//! The workstream tools (§8): what the engine checks before handing over to the host.

use std::sync::Arc;
use std::time::Duration;

use honeypot_core::{HumanRequestKind, WorkstreamStart};

use crate::artifacts::is_reserved;
use crate::execution::ctx::ExecutionCtx;
use crate::scheduler::WaitReason;
use crate::workstreams::{
    ChildRef, DelegateRequest, ParentInput, ParentRef, ParentRepo, WorkstreamHost,
    WorkstreamSummary,
};

use super::ToolRequest;
use super::ops::{CallerView, supervisor_only};
use super::{ToolError, ToolResponse};

fn host(ctx: &ExecutionCtx) -> Result<Arc<dyn WorkstreamHost>, ToolError> {
    ctx.services
        .workstream_host()
        .ok_or_else(|| ToolError::refused("workstreams are not available in this engine"))
}

/// The caller as a parent: a supervisor of a task that is not itself a workstream.
fn parent_ref(ctx: &ExecutionCtx, caller: &CallerView) -> Result<ParentRef, ToolError> {
    supervisor_only(caller)?;
    if ctx.task.parent.is_some() {
        return Err(ToolError::refused(
            "this task is itself a workstream: workstreams go one level deep only",
        ));
    }
    Ok(ParentRef {
        project: ctx.project.clone(),
        task: ctx.task.id.clone(),
        execution: ctx.id.clone(),
        agent: caller.info.name.clone(),
    })
}

/// The caller as a workstream agent.
fn child_ref(ctx: &ExecutionCtx, caller: &CallerView, tool: &str) -> Result<ChildRef, ToolError> {
    if ctx.task.parent.is_none() {
        return Err(ToolError::refused(format!(
            "{tool} is for the agents of a workstream, and this task is not one"
        )));
    }
    Ok(ChildRef {
        project: ctx.project.clone(),
        task: ctx.task.id.clone(),
        execution: ctx.id.clone(),
        agent: caller.info.name.clone(),
    })
}

fn all_final(summaries: &[WorkstreamSummary]) -> bool {
    summaries.iter().all(WorkstreamSummary::is_final)
}

pub(super) async fn run(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    request: ToolRequest,
) -> Result<ToolResponse, ToolError> {
    match request {
        ToolRequest::DelegateTask {
            project,
            key,
            title,
            description,
            success_criteria,
            orchestration,
            start,
            inputs,
            relaunch,
        } => {
            let parent = parent_ref(ctx, caller)?;
            let key = key.trim().to_owned();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(ToolError::invalid(
                    "`key` must be a short slug (letters, digits, - and _)",
                ));
            }
            if title.trim().is_empty() {
                return Err(ToolError::invalid("`title` is empty"));
            }
            let mut files = Vec::with_capacity(inputs.len());
            for name in inputs {
                if is_reserved(&name) {
                    return Err(ToolError::invalid(format!("{name} cannot be an input")));
                }
                let path = ctx.root_scope.artifacts.path(&name);
                if !path.is_file() {
                    return Err(ToolError::invalid(format!(
                        "no artifact {name:?} in this execution"
                    )));
                }
                files.push(ParentInput { name, path });
            }
            let outcome = host(ctx)?
                .delegate(DelegateRequest {
                    parent,
                    parent_title: ctx.task.title.clone(),
                    parent_repos: ctx
                        .workspace
                        .repos()
                        .iter()
                        .map(|r| ParentRepo {
                            name: r.name.clone(),
                            workdir: r.workdir.clone(),
                            branch: r.branch.clone(),
                        })
                        .collect(),
                    project: project.trim().into(),
                    key,
                    title: title.trim().to_owned(),
                    description,
                    success_criteria,
                    orchestration: orchestration.filter(|o| !o.trim().is_empty()),
                    start,
                    inputs: files,
                    relaunch,
                })
                .await?;
            Ok(ToolResponse::Delegated(outcome))
        }
        ToolRequest::TaskStatus { task } => {
            let parent = parent_ref(ctx, caller)?;
            let workstreams = host(ctx)?.status(&parent, task.as_deref()).await?;
            Ok(ToolResponse::Workstreams {
                all_final: all_final(&workstreams),
                workstreams,
            })
        }
        ToolRequest::WaitTask {
            tasks,
            timeout_seconds,
        } => {
            let parent = parent_ref(ctx, caller)?;
            let host = host(ctx)?;
            let targets = select(&*host, &parent, &tasks).await?;
            if let Some(follow_up) = targets
                .iter()
                .find(|w| w.start == WorkstreamStart::AfterParent && !w.is_final())
            {
                return Err(ToolError::refused(format!(
                    "{} starts after this task's own run succeeds: waiting for it here would never end",
                    follow_up.key.as_deref().unwrap_or(follow_up.task.as_str())
                )));
            }
            let (again_host, again_parent, again_tasks) =
                (Arc::clone(&host), parent.clone(), tasks.clone());
            let wait = async move {
                let mut changes = host.changes();
                loop {
                    changes.borrow_and_update();
                    let now = select(&*host, &parent, &tasks).await?;
                    let done = all_final(&now);
                    if done
                        || now
                            .iter()
                            .any(WorkstreamSummary::has_question_for_supervisor)
                    {
                        return Ok((done, now));
                    }
                    if changes.changed().await.is_err() {
                        return Ok((false, now));
                    }
                }
            };
            let bounded = async move {
                match timeout_seconds {
                    Some(secs) => tokio::time::timeout(Duration::from_secs(secs), wait)
                        .await
                        .ok(),
                    None => Some(wait.await),
                }
            };
            match caller.slot.wait(WaitReason::Workstreams, bounded).await {
                Some(Ok((all_final, workstreams))) => Ok(ToolResponse::Workstreams {
                    all_final,
                    workstreams,
                }),
                Some(Err(e)) => Err(e),
                None => {
                    // Timed out: the current summaries.
                    let workstreams = select(&*again_host, &again_parent, &again_tasks).await?;
                    Ok(ToolResponse::Workstreams {
                        all_final: false,
                        workstreams,
                    })
                }
            }
        }
        ToolRequest::MessageTask { task, text } => {
            let parent = parent_ref(ctx, caller)?;
            if text.trim().is_empty() {
                return Err(ToolError::invalid("`text` is empty"));
            }
            host(ctx)?.message(&parent, &task, &text).await?;
            Ok(ToolResponse::Ok)
        }
        ToolRequest::ReportProgress { note } => {
            let child = child_ref(ctx, caller, "report_progress")?;
            let note = note.trim();
            if note.is_empty() {
                return Err(ToolError::invalid("`note` is empty"));
            }
            host(ctx)?.report_progress(&child, note).await?;
            Ok(ToolResponse::Ok)
        }
        ToolRequest::AskParent { question } => {
            child_ref(ctx, caller, "ask_parent")?;
            if question.trim().is_empty() {
                return Err(ToolError::invalid("`question` is empty"));
            }
            // A human request of kind `ask_parent`: the host routes it to the parent
            // supervisor, or to the human. The agent gives its seat back meanwhile.
            let answer = ctx
                .ask_human_as(
                    &caller.info.step,
                    Some(&caller.info.id),
                    HumanRequestKind::AskParent,
                    question,
                    Some(&caller.slot),
                )
                .await?;
            Ok(ToolResponse::HumanAnswer { answer })
        }
        ToolRequest::AnswerQuestion { id, answer } => {
            let parent = parent_ref(ctx, caller)?;
            if answer.trim().is_empty() {
                return Err(ToolError::invalid("`answer` is empty"));
            }
            host(ctx)?.answer_question(&parent, &id, &answer).await?;
            Ok(ToolResponse::Ok)
        }
        ToolRequest::EscalateQuestion { id, note } => {
            let parent = parent_ref(ctx, caller)?;
            host(ctx)?
                .escalate_question(&parent, &id, note.as_deref())
                .await?;
            Ok(ToolResponse::Ok)
        }
        other => Err(ToolError::invalid(format!(
            "not a workstream tool: {other:?}"
        ))),
    }
}

/// The workstreams `wait_task` follows: the listed ones, or every `now` workstream.
async fn select(
    host: &dyn WorkstreamHost,
    parent: &ParentRef,
    targets: &[String],
) -> Result<Vec<WorkstreamSummary>, ToolError> {
    if targets.is_empty() {
        let all = host.status(parent, None).await?;
        return Ok(all
            .into_iter()
            .filter(|w| w.start == WorkstreamStart::Now)
            .collect());
    }
    let mut out = Vec::with_capacity(targets.len());
    for target in targets {
        let found = host.status(parent, Some(target)).await?;
        if found.is_empty() {
            return Err(ToolError::not_found(format!(
                "no workstream {target:?} for this task"
            )));
        }
        out.extend(found);
    }
    Ok(out)
}
