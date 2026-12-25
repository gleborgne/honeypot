//! What the runs of a task do to its review: the one asked at the launch starts when their work is
//! ready, and one that reads code which moves again is stopped.
//!
//! Each event is only a reason to look: what happens next is read from the journals.

use std::sync::Arc;

use honeypot_core::agent_review::AgentReview;
use honeypot_core::projection::TaskRecord;
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, TaskId};

use super::{end, launch};
use crate::core::Core;
use crate::error::ApiResult;

/// The task may stand somewhere else after this event.
pub(super) fn moves(event: &ExecutionEvent) -> bool {
    matches!(
        event,
        ExecutionEvent::StatusChanged { .. }
            | ExecutionEvent::AgentStatusChanged { .. }
            | ExecutionEvent::HumanRequested { .. }
            | ExecutionEvent::HumanAnswered { .. }
            | ExecutionEvent::RequestsWithdrawn { .. }
    )
}

/// `review`: the event comes from this review.
pub(super) fn spawn(core: &Arc<Core>, task: TaskId, review: Option<ExecutionId>) {
    let Ok(runtime) = core.task(&task) else {
        return;
    };
    let concerned = runtime.read(|state| {
        state.record.as_ref().is_some_and(|r| {
            r.agent_review_asked.is_some()
                || r.agent_review.as_ref().is_some_and(|a| a.is_running())
        })
    });
    if !concerned {
        return;
    }
    let core = Arc::clone(core);
    tokio::spawn(async move {
        if let Some(run) = review {
            end::look(&core, &task, &run).await;
        } else if let Err(e) = follow(&core, &task).await {
            tracing::warn!(%task, error = %e.message, "following the review of a task");
        }
    });
}

async fn follow(core: &Arc<Core>, task: &TaskId) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let gate = runtime.gate.lock().await;
    if core.is_stopping() {
        return Ok(());
    }
    let board = core.board();
    let Some(record) = board.tasks.get(task).filter(|r| !r.is_closed()) else {
        return Ok(());
    };
    if let Some(review) = record.agent_review.as_ref().filter(|r| r.is_running()) {
        if moved_on(core, record, review) {
            end::stop_running(core, task).await?;
        }
        return Ok(());
    }
    let Some(asked) = &record.agent_review_asked else {
        return Ok(());
    };
    let ready = matches!(
        core.exec_status(asked),
        Some(ExecutionStatus::WaitingReview | ExecutionStatus::Succeeded)
    );
    drop(gate);
    if ready {
        launch::start_asked(core, task, asked).await?;
    }
    Ok(())
}

/// What the reviewer reads is no longer what the human will: the work goes on, or they decided.
fn moved_on(core: &Core, record: &TaskRecord, review: &AgentReview) -> bool {
    let run = &review.reviewed;
    if let Some(request) = &review.request {
        let waits = core.read_exec(run, |state| state.pending.contains_key(request));
        if waits != Some(true) {
            return true;
        }
    }
    let below = record.runs_below(run).into_iter().map(|r| &r.execution);
    std::iter::once(run).chain(below).any(|run| {
        let works = matches!(
            core.exec_status(run),
            Some(ExecutionStatus::Queued | ExecutionStatus::Running)
        );
        works || core.engine.agents(run).iter().any(|a| a.status.is_live())
    })
}

/// At startup: the reviews whose work got ready just before the stop.
pub(crate) fn start_asked(core: &Arc<Core>) {
    let board = core.board();
    let asked = board
        .tasks
        .iter()
        .filter(|(_, r)| r.agent_review_asked.is_some());
    for (task, _) in asked {
        spawn(core, task.clone(), None);
    }
}
