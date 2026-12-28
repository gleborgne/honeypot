//! Approving the last review of a task and closing it, in one call (spec §8 "Closing a task").

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::answered::DeviceRef;
use honeypot_core::{ExecutionId, OpenChoice, RequestId};
use serde::Deserialize;

use super::ApiJson;
use super::inbox::is_final_review;
use super::points::settle;
use super::review::Words;
use super::review::decision::{self, Decided, Review};
use super::review::delivery;
use super::tasks::{self, CloseReport, TaskPath, is_active};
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
/// closes the task as `close` does. Refused, without approving, when steps are left after the
/// review or when another run works on the task. A review already answered is not an error: the
/// call goes on with the closing, so it can be sent again. With `open: "send_back"` the task goes
/// on: it is not closed.
pub async fn approve_and_close(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ApproveAndClose>,
) -> ApiResult<Json<CloseReport>> {
    let core = Arc::clone(&state.core);
    let task = path.task.clone();
    // Git looks at the code first.
    let approving = tokio::task::spawn_blocking(move || {
        let answer = approve(&core, &path, body);
        answer.map(|answer| (path, answer))
    });
    let (path, approved) = approving.await.map_err(ApiError::internal)??;
    let Some((execution, decided)) = approved else {
        return tasks::close(State(state), Path(path)).await;
    };
    if decided.open == Some(OpenChoice::SendBack) {
        return tasks::still_open(&state.core, &task, decided).map(Json);
    }
    finished(&state.core, &execution).await?;
    let Json(mut report) = tasks::close(State(state), Path(path)).await?;
    if decided.message.is_some() {
        return Err(delivery::unsent(true));
    }
    report.decided = decided;
    Ok(Json(report))
}

/// `None`: the review was answered before.
fn approve(
    core: &Core,
    path: &TaskPath,
    body: ApproveAndClose,
) -> ApiResult<Option<(ExecutionId, Decided)>> {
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
        let busy = record
            .executions
            .iter()
            .filter(|e| e.execution != execution)
            .any(|e| core.exec_status(&e.execution).is_some_and(is_active));
        if busy {
            return Err(ApiError::conflict(
                "execution_active",
                "the task has another execution in progress",
            ));
        }
        let review = Review {
            task: &path.task,
            run: &execution,
            request,
        };
        let decided = decision::approve(core, review, accepted, None, body.words, body.device)?;
        Ok(Some((execution, decided)))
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
