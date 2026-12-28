//! The message that comes with an approval, for the next step or for the finished agent.

use std::fmt::Write as _;

use honeypot_core::{ExecutionId, ExecutionStatus};
use honeypot_engine::messages;
use honeypot_harness::UserMessage;

use crate::api::afterword::{agent_in_charge, write_to_quiet};
use crate::api::approve_close::finished;
use crate::api::tasks::unknown_task;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Pass the images of a gate with its feedback, using stable files in the run's attachments.
pub(super) fn feedback(core: &Core, run: &ExecutionId, message: UserMessage) -> ApiResult<String> {
    let mut text = message.text;
    if !message.images.is_empty() {
        let exec = core.exec_ref(run).ok_or_else(|| {
            ApiError::not_found("unknown_execution", format!("no execution {run}"))
        })?;
        let dir = exec.folder.run_attachments(run);
        let id = messages::new_message_id();
        for attachment in messages::store_attachments(&dir, &id, &message.images)? {
            let _ = write!(
                text,
                "\n\n![{}](<{}>)",
                attachment.file,
                dir.join(&attachment.file).display()
            );
        }
    }
    Ok(text)
}

/// Only the call that recorded the approval gets here. A replay of the request cannot
/// enqueue another message. Wait until conversation continuation can open the run again.
pub(in crate::api) async fn after_review(
    core: &Core,
    run: &ExecutionId,
    message: UserMessage,
) -> ApiResult<()> {
    let sent = send(core, run, message).await;
    if let Err(error) = sent {
        tracing::warn!(execution = %run, error = %error.message, "approval message was not delivered");
        return Err(unsent(false));
    }
    Ok(())
}

async fn send(core: &Core, run: &ExecutionId, message: UserMessage) -> ApiResult<()> {
    finished(core, run).await?;
    let gone = || ApiError::not_found("unknown_agent", format!("no finished agent in {run}"));
    let exec = core.exec_ref(run).ok_or_else(gone)?;
    let runtime = core.task(&exec.task)?;
    let _hold = runtime.gate.lock().await;
    let board = core.board();
    let record = board
        .tasks
        .get(&exec.task)
        .ok_or_else(|| unknown_task(&exec.task))?;
    if record.is_closed() || core.exec_status(run) != Some(ExecutionStatus::Succeeded) {
        return Err(gone());
    }
    let agent = agent_in_charge(&exec, run).ok_or_else(gone)?;
    write_to_quiet(core, run, &exec, record, &agent, message, false).await?;
    core.wake_task_of(run);
    Ok(())
}

pub(in crate::api) fn unsent(closed: bool) -> ApiError {
    if closed {
        ApiError::conflict(
            "closed_review_message_unsent",
            "the review was approved and the task was closed, the message was not sent",
        )
    } else {
        ApiError::conflict(
            "approval_message_unsent",
            "the review was approved but the message could not be sent",
        )
    }
}
