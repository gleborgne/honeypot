//! The end of a review: its opinion, why it gave none, or the human who stops it. The caller of
//! everything here but [`look`] holds the gate of the task.

use std::sync::Arc;

use honeypot_core::agent_review::{ReviewFailure, ReviewOpinion, ReviewedCriterion};
use honeypot_core::event::{AgentReviewChange, ReviewDone};
use honeypot_core::projection::{ExecutionState, TaskRecord};
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, TaskId};
use honeypot_engine::artifacts::VERDICT;
use honeypot_engine::tools::{Verdict, VerdictRecord};
use honeypot_engine::{INVALID_ANSWER, NO_VERDICT};

use super::journal;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// The runs of the review that work now.
pub(super) fn running(core: &Core, task: &TaskId) -> Vec<ExecutionId> {
    let Ok(runtime) = core.task(task) else {
        return Vec::new();
    };
    runtime.read(|state| {
        let record = state.record.as_ref();
        let review = record.and_then(|r| r.agent_review.as_ref());
        review.map_or_else(Vec::new, |review| review.running())
    })
}

/// Stops the review that works, if any. The opinions still to come do not come back; those already
/// given stay.
pub(in crate::api) async fn stop_running(core: &Core, task: &TaskId) -> ApiResult<bool> {
    let runs = running(core, task);
    for run in &runs {
        journal(core, task, run, AgentReviewChange::Stopped)?;
    }
    for run in &runs {
        cancel(core, run).await;
    }
    Ok(!runs.is_empty())
}

async fn cancel(core: &Core, run: &ExecutionId) {
    if core.engine.open_executions().contains(run)
        && let Err(e) = core.engine.cancel(run).await
    {
        tracing::debug!(execution = %run, error = %e, "stopping a review");
    }
}

/// The run of a review ended, or cannot go on: writes down what came out of it, once.
pub(super) async fn look(core: &Arc<Core>, task: &TaskId, run: &ExecutionId) {
    let Ok(runtime) = core.task(task) else {
        return;
    };
    let _gate = runtime.gate.lock().await;
    // A stop of the service ends the run too: the next start says that it was cut.
    if core.is_stopping() || !running(core, task).contains(run) {
        return;
    }
    let (at, of, id) = (Arc::clone(core), task.clone(), run.clone());
    let read = tokio::task::spawn_blocking(move || {
        let state = at.exec_state(&id)?;
        let board = at.board();
        outcome(&at, board.tasks.get(&of)?, &id, &state)
    });
    let change = match read.await {
        Ok(Some(change)) => change,
        Ok(None) => return,
        Err(e) => {
            tracing::error!(execution = %run, error = %e, "reading the end of a review");
            return;
        }
    };
    if let Err(e) = journal(core, task, run, change) {
        tracing::error!(execution = %run, error = %e.message, "cannot journal the end of a review");
    }
    cancel(core, run).await;
}

/// `None`: it still works.
fn outcome(
    core: &Core,
    record: &TaskRecord,
    run: &ExecutionId,
    state: &ExecutionState,
) -> Option<AgentReviewChange> {
    use ExecutionStatus as S;
    let status = state.status();
    if matches!(status, S::Queued | S::Running | S::Paused) {
        return None;
    }
    let folder = core.exec_ref(run)?.folder;
    let path = folder.run_artifacts(run).join(VERDICT);
    let error = |message| failed(ReviewFailure::Error { message });
    match std::fs::read(path) {
        Ok(text) => {
            return Some(match serde_json::from_slice::<VerdictRecord>(&text) {
                Ok(verdict) => AgentReviewChange::Done(Box::new(done(record, state, verdict))),
                Err(e) => error(e.to_string()),
            });
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // It gave an opinion, and the disk refuses it: never "no opinion".
        Err(e) => return Some(error(e.to_string())),
    }
    if status == S::Cancelled {
        return Some(AgentReviewChange::Stopped);
    }
    if status == S::PausedQuota {
        return Some(failed(ReviewFailure::OutOfQuota));
    }
    let message = state.status_reason.clone().unwrap_or_default();
    Some(failed(match message.as_str() {
        INVALID_ANSWER => ReviewFailure::InvalidAnswer,
        NO_VERDICT => ReviewFailure::NoVerdict,
        // It asked something, or its run ended well without an answer.
        _ if status != S::Failed => ReviewFailure::NoVerdict,
        _ => account(&folder.run_events(run)).unwrap_or(match message.is_empty() {
            true => ReviewFailure::NoVerdict,
            false => ReviewFailure::Error { message },
        }),
    }))
}

fn failed(reason: ReviewFailure) -> AgentReviewChange {
    AgentReviewChange::Failed { reason }
}

/// What its account refused, from the journal of the run.
fn account(journal: &std::path::Path) -> Option<ReviewFailure> {
    let events = honeypot_store::read_from::<ExecutionEvent>(journal, 1).ok()?;
    events.iter().rev().find_map(|e| match e.event {
        ExecutionEvent::AgentSignedOut { .. } => Some(ReviewFailure::SignedOut),
        ExecutionEvent::AgentOutOfCredit(_) => Some(ReviewFailure::OutOfQuota),
        _ => None,
    })
}

fn done(record: &TaskRecord, state: &ExecutionState, verdict: VerdictRecord) -> ReviewDone {
    let mut remarks = verdict.remarks;
    for remark in &mut remarks {
        // A number that names nothing the human wrote says nothing.
        remark.point = remark.point.filter(|id| record.point(*id).is_some());
    }
    let summary = verdict.points.iter().map(|p| p.trim());
    let summary: Vec<&str> = summary.filter(|p| !p.is_empty()).collect();
    let criteria = verdict.criteria.into_iter().filter_map(|c| {
        Some(ReviewedCriterion {
            id: c.id?,
            passed: c.met,
            note: c.comment,
        })
    });
    let spent = state.tokens.total();
    ReviewDone {
        opinion: match verdict.verdict {
            Verdict::Approved => ReviewOpinion::Approved,
            Verdict::ChangesRequested => ReviewOpinion::ChangesRequested,
        },
        summary: (!summary.is_empty()).then(|| summary.join(" ")),
        remarks,
        criteria: criteria.collect(),
        // A part of the price is not a price.
        tokens: spent.known.filter(|_| spent.is_complete()),
    }
}

/// At startup: nobody goes on with a review that a stop cut.
pub(crate) fn settle_all(core: &Core) {
    let tasks: Vec<TaskId> = core.board().tasks.keys().cloned().collect();
    for task in tasks {
        for run in running(core, &task) {
            if let Err(e) = settle(core, &task, &run) {
                tracing::error!(%task, error = %e.message, "cannot journal the end of a cut review");
            }
        }
    }
}

fn settle(core: &Core, task: &TaskId, run: &ExecutionId) -> Result<(), ApiError> {
    // It may have given its opinion just before.
    let board = core.board();
    let given = board.tasks.get(task).and_then(|record| {
        let state = core.exec_state(run)?;
        match outcome(core, record, run, &state)? {
            done @ AgentReviewChange::Done(_) => Some(done),
            _ => None,
        }
    });
    let change = given.unwrap_or_else(|| failed(ReviewFailure::Interrupted));
    journal(core, task, run, change)
}
