//! Approving the last review of a task and closing it, in one call (spec §8 "Closing a task").

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::answered::DeviceRef;
use honeypot_core::{ExecutionId, OpenChoice, RequestId, TaskId};
use honeypot_engine::tools::Verdict;
use serde::Deserialize;

use super::ApiJson;
use super::inbox::is_final_review;
use super::points::settle;
use super::review::Words;
use super::review::decision::{self, Decided, Review};
use super::review::delivery;
use super::tasks::{self, CloseReport, TaskPath, is_active, unknown_task};
use super::verdict;
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// How long the run may take to finish once its last review is approved: its agents stop.
const FINISH_LIMIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);

#[derive(Deserialize)]
pub struct ApproveAndClose {
    /// The review the human saw.
    request: RequestId,
    #[serde(flatten)]
    words: Words,
    #[serde(default)]
    device: Option<DeviceRef>,
}

/// `POST /tasks/{t}/approve-and-close`: approves the review, waits for the end of its run, then
/// closes the task as `close` does. The other runs of the task that only wait for their own last
/// review are approved with it: the human is done with the task. Refused, without approving, when
/// steps are left after the review or when another run works on the task. A review already answered is not an error: the
/// call goes on with the closing, so it can be sent again. With `open: "send_back"` the task goes
/// on: it is not closed.
pub async fn approve_and_close(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ApproveAndClose>,
) -> ApiResult<Json<CloseReport>> {
    let core = Arc::clone(&state.core);
    let task = path.task.clone();
    let device = body.device.clone();
    // Git looks at the code first.
    let approving = tokio::task::spawn_blocking(move || {
        let answer = approve(&core, &path, body);
        answer.map(|answer| (path, answer))
    });
    let (path, approved) = approving.await.map_err(ApiError::internal)??;
    let Some(Approved {
        run,
        others,
        decided,
    }) = approved
    else {
        return tasks::close(State(state), Path(path), Default::default()).await;
    };
    if decided.open == Some(OpenChoice::SendBack) {
        return tasks::still_open(&state.core, &task, decided).map(Json);
    }
    let core = Arc::clone(&state.core);
    let (of, open) = (task.clone(), decided.open);
    let mut runs = vec![run];
    runs.extend(others.iter().map(|(run, _)| run.clone()));
    let approving = tokio::task::spawn_blocking(move || {
        (others.iter()).try_for_each(|(run, request)| {
            approve_beside(&core, &of, run, request, open, device.clone())
        })
    });
    approving.await.map_err(ApiError::internal)??;
    for run in &runs {
        finished(&state.core, run).await?;
    }
    let Json(mut report) = tasks::close(State(state), Path(path), Default::default()).await?;
    if decided.message.is_some() {
        return Err(delivery::unsent(true));
    }
    report.decided = decided;
    Ok(Json(report))
}

/// The review the human saw is approved.
struct Approved {
    run: ExecutionId,
    /// The other runs of the task, that wait for nothing but their last review.
    others: Vec<(ExecutionId, RequestId)>,
    decided: Decided,
}

/// The last review `run` waits for, when nothing else goes on in it and no reviewer asks for
/// changes: closing the task answers it too.
fn only_waits(core: &Core, run: &ExecutionId) -> Option<RequestId> {
    let state = core.engine.state(run)?;
    let mut pending = state.pending.iter();
    let (request, asked) = pending.next()?;
    if pending.next().is_some() || !is_final_review(&state, asked) || state.is_held(asked) {
        return None;
    }
    let artifacts = core.exec_ref(run)?.folder.run_artifacts(run);
    let verdict = verdict::of_run(&state, &artifacts);
    let blocked = verdict.is_some_and(|v| v.verdict == Verdict::ChangesRequested);
    (!blocked).then(|| request.clone())
}

/// Approves the last review of another run of the task. `open`: what the human chose for the
/// points still open, asked for before anything was approved.
fn approve_beside(
    core: &Core,
    task: &TaskId,
    run: &ExecutionId,
    request: &RequestId,
    open: Option<OpenChoice>,
    device: Option<DeviceRef>,
) -> ApiResult<()> {
    decision::with_accepted(core, task, run, |accepted| {
        let Some(state) = core.engine.state(run) else {
            return Ok(());
        };
        if !state.pending.contains_key(request) {
            return Ok(());
        }
        // Runs that share a folder see the work of each other as changes made by hand. Nothing is
        // lost: closing keeps what is not committed.
        let gate = core.engine.gate_edits(run)?;
        let words = Words::about(gate.map(|gate| gate.edits.revision));
        let board = core.board();
        let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        let left = decision::left_behind(core, record, run, &state);
        let words = words.with_open(open.filter(|_| !left.is_empty()));
        let review = Review { task, run, request };
        decision::approve(core, review, accepted, None, words, device).map(drop)
    })
}

/// `None`: the review was answered before.
fn approve(core: &Core, path: &TaskPath, body: ApproveAndClose) -> ApiResult<Option<Approved>> {
    let request = &body.request;
    let asking = || -> ApiResult<_> {
        let board = path.board(core)?;
        let mut runs = path.find(&board)?.executions.iter();
        Ok(runs.find_map(|e| {
            let run = core.engine.state(&e.execution)?;
            let pending = run.pending.get(request)?;
            Some((e.execution.clone(), is_final_review(&run, pending)))
        }))
    };
    let Some((run, _)) = asking()? else {
        // Before the task closes: what a stop left on its way.
        let runtime = core.task(&path.task)?;
        let _gate = runtime.gate.blocking_lock();
        settle(core, &path.task)?;
        return Ok(None);
    };
    // No launch between the checks and the answer.
    decision::with_accepted(core, &path.task, &run, |accepted| {
        let Some((execution, last)) = asking()? else {
            return Ok(None);
        };
        let board = path.board(core)?;
        let record = path.find(&board)?;
        if !last {
            return Err(ApiError::conflict(
                "steps_left",
                "this request is not a review that ends its run",
            ));
        }
        let mut others = Vec::new();
        let active = (record.executions.iter())
            .map(|e| &e.execution)
            .filter(|run| **run != execution)
            .filter(|run| core.exec_status(run).is_some_and(is_active));
        for run in active {
            let Some(request) = only_waits(core, run) else {
                return Err(ApiError::conflict(
                    "execution_active",
                    "the task has another execution in progress",
                ));
            };
            // Asked before anything is approved.
            if body.words.open().is_none()
                && let Some(state) = core.engine.state(run)
            {
                let left = decision::left_behind(core, record, run, &state);
                if !left.is_empty() {
                    return Err(decision::still_open(left));
                }
            }
            others.push((run.clone(), request));
        }
        let review = Review {
            task: &path.task,
            run: &execution,
            request,
        };
        let decided = decision::approve(core, review, accepted, None, body.words, body.device)?;
        Ok(Some(Approved {
            run: execution,
            others,
            decided,
        }))
    })
}

pub(super) async fn finished(core: &Core, execution: &ExecutionId) -> ApiResult<()> {
    let finished = async {
        while core.engine.open_executions().contains(execution) {
            tokio::time::sleep(POLL).await;
        }
    };
    tokio::time::timeout(FINISH_LIMIT, finished)
        .await
        .map_err(|_| {
            ApiError::conflict(
                "still_finishing",
                format!("the review is approved, execution {execution} is still finishing"),
            )
        })
}
