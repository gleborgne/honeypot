//! Execution lifecycle in the cockpit: the main action, what can be cancelled or resumed,
//! and why it stopped.

use honeypot_client::*;
use honeypot_core::ExecutionStatus;

/// The main action of the cockpit action bar: what the human most likely wants next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryAction {
    /// Paused, interrupted or paused on a quota: run it again.
    Resume,
    /// Requests of this execution wait in the inbox.
    Answer(usize),
    OpenReview,
    /// It worked: read what came out of it.
    SeeResult,
    /// Ended: launch a new execution of the task.
    Relaunch,
}

pub fn primary_action(status: ExecutionStatus, waiting: usize) -> Option<PrimaryAction> {
    match status {
        ExecutionStatus::Paused | ExecutionStatus::Interrupted | ExecutionStatus::PausedQuota => {
            Some(PrimaryAction::Resume)
        }
        ExecutionStatus::WaitingReview => Some(PrimaryAction::OpenReview),
        _ if waiting > 0 => Some(PrimaryAction::Answer(waiting)),
        ExecutionStatus::Succeeded => Some(PrimaryAction::SeeResult),
        ExecutionStatus::Failed | ExecutionStatus::Cancelled => Some(PrimaryAction::Relaunch),
        _ => None,
    }
}

/// It asked something, or its work is to review.
pub fn waits_for_human(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    )
}

/// The engine holds the execution in memory (pause, cancel the step): it runs or waits.
pub fn is_live(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Queued
            | ExecutionStatus::Running
            | ExecutionStatus::WaitingAnswer
            | ExecutionStatus::WaitingReview
            | ExecutionStatus::Paused
            | ExecutionStatus::PausedQuota
    )
}

/// A step runs now and can be cancelled.
pub fn can_cancel_step(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Running | ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    )
}

/// The whole execution can be cancelled (an interrupted one too: it then ends for good).
pub fn can_cancel_execution(status: ExecutionStatus) -> bool {
    is_live(status) || status == ExecutionStatus::Interrupted
}

/// A new run may start. One that was stopped half-way is resumed, never doubled.
pub fn can_start(status: Option<ExecutionStatus>) -> bool {
    status.is_none_or(|s| !can_cancel_execution(s))
}

/// The explanation panel under the header: `(title key, help key)`.
pub fn reason_keys(status: ExecutionStatus) -> Option<(&'static str, Option<&'static str>)> {
    Some(match status {
        ExecutionStatus::Failed => (
            "ui.lifecycle.reason.failed_title",
            Some("ui.lifecycle.reason.failed_help"),
        ),
        ExecutionStatus::Interrupted => (
            "ui.lifecycle.reason.interrupted_title",
            Some("ui.lifecycle.reason.interrupted_help"),
        ),
        ExecutionStatus::PausedQuota => (
            "ui.lifecycle.reason.paused_title",
            Some("ui.lifecycle.reason.paused_help"),
        ),
        ExecutionStatus::Cancelled => ("ui.lifecycle.reason.cancelled_title", None),
        _ => return None,
    })
}

/// The executions "Resume all" resumes: the stopped ones (interrupted, paused, paused on a
/// quota) of these tasks.
pub fn resumable(tasks: &[&TaskCard]) -> Vec<honeypot_core::ExecutionId> {
    tasks
        .iter()
        .filter(|t| {
            matches!(
                t.status,
                Some(
                    ExecutionStatus::Interrupted
                        | ExecutionStatus::Paused
                        | ExecutionStatus::PausedQuota
                )
            )
        })
        .filter_map(|t| t.activity.execution.clone())
        .collect()
}

#[cfg(test)]
mod tests;
