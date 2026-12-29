//! Points go out once. The journal says that they are about to go, then what became of them. When
//! the service stops in between, [`settle`] looks at what really went out: the action is never
//! done again.

use honeypot_core::projection::{OpenSending, TaskRecord, holds_point};
use honeypot_core::{
    EventEnvelope, ExecutionEvent, ExecutionId, HumanAnswer, PointsSending, PointsTo, ProjectId,
    RequestId, TaskEvent, TaskId,
};
use honeypot_engine::artifacts::TASK_MD;
use honeypot_store::{StoreError, TaskLayout};

use super::carried::look;
use super::to_task::finish_moves;
use crate::api::review::decision;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// Journals that the points are about to go out. The caller holds the gate of the task, and
/// settled what was left open.
pub(crate) fn announce(
    core: &Core,
    task: &TaskId,
    ids: Vec<u64>,
    to: PointsTo,
) -> ApiResult<PointsSending> {
    let intent = PointsSending {
        key: uuid::Uuid::new_v4().to_string(),
        ids,
        to,
    };
    core.append_task(
        task,
        TaskEvent::PointsSubmitted {
            ids: Vec::new(),
            execution: match &intent.to {
                PointsTo::Launch { .. } => ExecutionId::from(""),
                PointsTo::Review { execution, .. }
                | PointsTo::Agent { execution, .. }
                | PointsTo::Approval { execution, .. } => execution.clone(),
            },
            sending: Some(intent.clone()),
            settles: None,
        },
    )?;
    Ok(intent)
}

/// The points went to `run`; `None`: nothing went out, they are drafts again.
fn close(
    core: &Core,
    task: &TaskId,
    intent: &PointsSending,
    run: Option<&ExecutionId>,
) -> ApiResult<()> {
    let event = TaskEvent::PointsSubmitted {
        ids: run.map(|_| intent.ids.clone()).unwrap_or_default(),
        execution: run.cloned().unwrap_or_else(|| ExecutionId::from("")),
        sending: None,
        settles: Some(intent.key.clone()),
    };
    core.append_task(task, event)?;
    Ok(())
}

/// [`close`], right after the action. Its result stands even when the journal refuses the line:
/// [`settle`] finds out later.
pub(crate) fn closed(
    core: &Core,
    task: &TaskId,
    intent: &PointsSending,
    run: Option<&ExecutionId>,
) {
    if let Err(e) = close(core, task, intent, run) {
        tracing::error!(task = %task, error = %e, "cannot journal what became of the points");
    }
}

/// The plan of the task was launched as `run`: it is not due any more. False when the journal
/// refuses the line: the intention stays open then, and [`settle`] says it later.
pub(crate) fn unplanned(core: &Core, task: &TaskId, run: &ExecutionId) -> bool {
    let reason = Some(format!("started as {run}"));
    let written = core.append_task(task, TaskEvent::LaunchUnscheduled { reason });
    if let Err(e) = &written {
        tracing::error!(task = %task, error = %e, "cannot journal the end of a planned launch");
    }
    written.is_ok()
}

/// At service start, before anything can be launched or answered.
pub(crate) fn settle_all(core: &Core) {
    let deleting = core.deleting_tasks();
    for task in core.board().tasks.keys().filter(|t| !deleting.contains(*t)) {
        if let Err(e) = settle(core, task) {
            tracing::error!(task = %task, error = %e, "cannot tell whether the points were sent");
        }
    }
    finish_moves(core);
}

/// Ends every intention a stop, or a journal that could not be written, left open. The caller
/// holds the gate of the task: nothing is on its way. An intention whose run cannot be read stays
/// open and the command is refused: its points may be with an agent, and would leave twice.
pub(crate) fn settle(core: &Core, task: &TaskId) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let state = runtime.state();
    let Some(record) = &state.record else {
        return Ok(());
    };
    for open in &state.sending {
        let ids = &open.intent.ids;
        let run = match &open.intent.to {
            PointsTo::Launch {
                project,
                orchestration,
            } => match &open.run {
                Some(run) => Some(run.clone()),
                None => {
                    let found = unknown_run(&runtime.folder, record, open, ids)?;
                    if let Some(run) = &found {
                        adopt(core, task, &runtime.folder, run, project, orchestration)?;
                    }
                    found
                }
            },
            PointsTo::Review { execution, request } => {
                was_answered(&runtime.folder, execution, request, ids)?.then(|| execution.clone())
            }
            PointsTo::Agent {
                execution, message, ..
            } => was_written(&runtime.folder, execution, message)?.then(|| execution.clone()),
            PointsTo::Approval {
                execution,
                request,
                choice,
                accepted,
            } => {
                if was_approved(&runtime.folder, execution, request)?
                    && let Err(e) = decision::apply(core, task, execution, *choice, ids, accepted)
                {
                    // The next command tries again: the points must not hold the task.
                    tracing::error!(task = %task, error = %e, "the points an approval left");
                    continue;
                }
                None
            }
        };
        tracing::info!(task = %task, points = ?open.intent.ids, run = ?run, "points left on their way");
        // The launch ran the plan of the task. Said first: the closed intention says nothing of it.
        let launched = (run.as_ref()).filter(|_| matches!(open.intent.to, PointsTo::Launch { .. }));
        let planned = (state.scheduled.as_ref()).is_some_and(|p| p.scheduled_at <= open.at);
        if let Some(run) = launched.filter(|_| planned)
            && !unplanned(core, task, run)
        {
            continue;
        }
        close(core, task, &open.intent, run.as_ref())?;
    }
    look(core, task)
}

/// The run the launch created, when the task did not hear of it: it began after the intention,
/// its agents could start, and its request holds the points.
fn unknown_run(
    folder: &TaskLayout,
    record: &TaskRecord,
    open: &OpenSending,
    ids: &[u64],
) -> ApiResult<Option<ExecutionId>> {
    let runs = folder.run_ids().map_err(ApiError::internal)?;
    let unknown = |run: &ExecutionId| record.execution(run).is_none() && !record.is_review(run);
    for run in runs.into_iter().filter(unknown) {
        let events = run_events(folder, &run)?;
        let began = events.first().is_some_and(|e| e.ts >= open.at);
        let ready = |e: &ExecutionEvent| matches!(e, ExecutionEvent::WorkspacePrepared { .. });
        if !began || !events.iter().any(|e| ready(&e.event)) {
            continue;
        }
        match std::fs::read_to_string(folder.run_artifacts(&run).join(TASK_MD)) {
            Ok(request) if holds(&request, ids) => return Ok(Some(run)),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ApiError::internal(e)),
        }
    }
    Ok(None)
}

/// The task hears of a run the service stopped too early to journal.
fn adopt(
    core: &Core,
    task: &TaskId,
    folder: &TaskLayout,
    run: &ExecutionId,
    project: &ProjectId,
    orchestration: &str,
) -> ApiResult<()> {
    core.register_execution(
        run.clone(),
        ExecRef {
            project: project.clone(),
            task: task.clone(),
            folder: folder.clone(),
            orchestration: orchestration.to_owned(),
            reviews: false,
        },
    );
    core.append_task(
        task,
        TaskEvent::ExecutionCreated {
            chat: None,
            execution: run.clone(),
            project: project.clone(),
            orchestration: orchestration.to_owned(),
            origin: None,
        },
    )?;
    Ok(())
}

/// The run has the corrections. Somebody may have answered the same review without them.
fn was_answered(
    folder: &TaskLayout,
    run: &ExecutionId,
    asked: &RequestId,
    ids: &[u64],
) -> Result<bool, StoreError> {
    Ok(run_events(folder, run)?.iter().any(|e| {
        matches!(&e.event, ExecutionEvent::HumanAnswered {
            request,
            answer: HumanAnswer::Reject { feedback },
            ..
        } if request == asked && holds(feedback, ids))
    }))
}

fn was_approved(
    folder: &TaskLayout,
    run: &ExecutionId,
    asked: &RequestId,
) -> Result<bool, StoreError> {
    Ok(run_events(folder, run)?.iter().any(|e| {
        matches!(&e.event, ExecutionEvent::HumanAnswered {
            request,
            answer: HumanAnswer::Approve { .. },
            ..
        } if request == asked)
    }))
}

/// The run journaled the message. [`look`] says next whether it was read.
fn was_written(folder: &TaskLayout, run: &ExecutionId, message: &str) -> Result<bool, StoreError> {
    let events = run_events(folder, run)?;
    let written =
        |e: &ExecutionEvent| matches!(e, ExecutionEvent::HumanMessage { id, .. } if id == message);
    Ok(events.iter().any(|e| written(&e.event)))
}

fn holds(text: &str, ids: &[u64]) -> bool {
    ids.iter().all(|id| holds_point(text, *id))
}

/// What the run journaled. A journal that holds a broken line is an empty one: no agent can work
/// in that run any more, and the points must not be lost with it. A journal the disk refuses for
/// now says nothing: the caller waits for the next occasion.
pub(super) fn run_events(
    folder: &TaskLayout,
    run: &ExecutionId,
) -> Result<Vec<EventEnvelope<ExecutionEvent>>, StoreError> {
    honeypot_store::read_from(folder.run_events(run), 1).or_else(|e| {
        tracing::warn!(execution = %run, error = %e, "cannot read the journal of a run");
        match e {
            StoreError::Io { .. } => Err(e),
            _ => Ok(Vec::new()),
        }
    })
}
