//! Writing to an agent, whether it works or has finished (spec §8 "Thread of a task"): a
//! finished agent takes its conversation up again, and an interrupted run goes on. The state
//! of the task never refuses a message: a closed task is reopened by it.

use std::sync::Arc;

use honeypot_core::projection::{TaskRecord, lanes};
use honeypot_core::{AgentRef, ExecutionEvent, ExecutionId, ExecutionStatus, TaskEvent, TaskId};
use honeypot_engine::messages::{Sending, SentMessage};
use honeypot_engine::{EngineError, Left};
use honeypot_harness::UserMessage;

use super::control::{check_not_review, resume_locked};
use super::runs::{spec_of_run, started_runs};
use super::tasks::unknown_task;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// Sends a message of the human to an agent of `execution`.
pub(super) async fn write_to(
    core: &Core,
    execution: &ExecutionId,
    agent: &str,
    message: UserMessage,
    sending: impl Into<Sending>,
) -> ApiResult<SentMessage> {
    let sending = sending.into();
    if let Some(sent) = write_live(core, execution, agent, &message, &sending)? {
        return Ok(sent);
    }
    let exec = run_of(core, execution)?;
    // Neither a launch, a resume, a close nor a deletion of the task meanwhile.
    let runtime = core.task(&exec.task)?;
    let _gate = runtime.gate.lock().await;
    write_holding(core, execution, agent, message, sending).await
}

fn run_of(core: &Core, execution: &ExecutionId) -> ApiResult<ExecRef> {
    core.exec_ref(execution).ok_or_else(|| {
        ApiError::not_found("unknown_execution", format!("no execution {execution}"))
    })
}

/// `None`: the agent does not work now.
fn write_live(
    core: &Core,
    execution: &ExecutionId,
    agent: &str,
    message: &UserMessage,
    sending: &Sending,
) -> ApiResult<Option<SentMessage>> {
    let sent = core
        .engine
        .send_message(execution, agent, message.clone(), sending.clone());
    match sent {
        Err(
            EngineError::UnknownExecution(_)
            | EngineError::UnknownAgent(_)
            | EngineError::AgentNotRunning(_),
        ) => Ok(None),
        sent => {
            let sent = sent?;
            core.wake_task_of(execution);
            Ok(Some(sent))
        }
    }
}

/// [`write_to`], for a caller that holds the gate of the task.
pub(super) async fn write_holding(
    core: &Core,
    execution: &ExecutionId,
    agent: &str,
    message: UserMessage,
    sending: impl Into<Sending>,
) -> ApiResult<SentMessage> {
    let sending = sending.into();
    if let Some(sent) = write_live(core, execution, agent, &message, &sending)? {
        return Ok(sent);
    }
    let exec = run_of(core, execution)?;
    let board = core.board();
    let record = board
        .tasks
        .get(&exec.task)
        .ok_or_else(|| unknown_task(&exec.task))?;
    let sent = write_to_quiet(core, execution, &exec, record, agent, message, sending).await?;
    // Only once the message is sent: a refused one leaves the task closed.
    if record.is_closed() {
        core.append_task(&exec.task, TaskEvent::TaskReopened)?;
    }
    core.wake_task_of(execution);
    Ok(sent)
}

/// [`write_to`] an agent that does not work, for a caller that holds the gate of the task.
pub(super) async fn write_to_quiet(
    core: &Core,
    execution: &ExecutionId,
    exec: &ExecRef,
    record: &TaskRecord,
    agent: &str,
    message: UserMessage,
    sending: impl Into<Sending>,
) -> ApiResult<SentMessage> {
    let sending = sending.into();
    if core.exec_status(execution) == Some(ExecutionStatus::Interrupted) {
        check_not_review(exec)?;
        let engine = core.engine.clone();
        let (id, folder) = (execution.clone(), exec.folder.clone());
        let (to, text) = (agent.to_owned(), message.clone());
        let known = sending.id.clone();
        // It reads the journal of the run.
        let left = tokio::task::spawn_blocking(move || {
            engine.leave_message(&id, &folder, &to, &text, known.as_deref())
        })
        .await
        .map_err(ApiError::internal)??;
        match left {
            Left::ForResume(sent) => {
                resume_locked(core, execution, exec, record).await?;
                return Ok(sent);
            }
            Left::AfterResume => resume_locked(core, execution, exec, record).await?,
            Left::Alone => {}
        }
    }
    let mut task = spec_of_run(&exec.task, record, execution);
    super::points::restore(record, execution, &mut task.description);
    task.started_runs = started_runs(core, record, execution);
    let sent = core
        .engine
        .continue_agent(
            &exec.project,
            execution,
            &exec.folder,
            task,
            agent,
            message,
            sending,
        )
        .await?;
    // Its journal grows again.
    core.forget_settled(execution);
    Ok(sent)
}

/// The agent that answers for a task where nobody works: the one in charge of the last run
/// the human started.
pub(super) fn last_in_charge(core: &Core, record: &TaskRecord) -> Option<AgentRef> {
    let mut runs = record.executions.iter().rev();
    runs.find_map(|run| {
        let exec = core
            .exec_ref(&run.execution)
            .filter(|_| run.origin.is_none())?;
        Some(AgentRef {
            execution: run.execution.clone(),
            agent: agent_in_charge(&exec, &run.execution)?,
        })
    })
}

pub(super) fn agent_in_charge(exec: &ExecRef, run: &ExecutionId) -> Option<String> {
    let events =
        honeypot_store::read_from::<ExecutionEvent>(exec.folder.run_events(run), 1).ok()?;
    lanes(&events)
        .into_iter()
        .rev()
        .find(|lane| lane.parent.is_none())
        .map(|lane| lane.id)
}

/// Refuses while an agent of the task answers the human: its folder must not go away.
pub(super) fn check_quiet(core: &Arc<Core>, task: &TaskId, record: &TaskRecord) -> ApiResult<()> {
    let open = core.engine.open_executions();
    match record
        .executions
        .iter()
        .find(|e| open.contains(&e.execution))
    {
        Some(_) => Err(ApiError::conflict(
            "agent_talking",
            format!("an agent of task {task} is answering the user"),
        )),
        None => Ok(()),
    }
}
