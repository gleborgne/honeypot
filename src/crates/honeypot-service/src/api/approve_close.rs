//! Approving the last review of a task and closing it, in one call (spec §8 "Closing a task").

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::{HumanAnswer, RequestId};
use serde::Deserialize;

use super::ApiJson;
use super::inbox::is_final_review;
use super::review::Words;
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
}

/// `POST /tasks/{t}/approve-and-close`: approves the review, waits for the end of its run, then
/// closes the task as `close` does. Refused, without approving, when steps are left after the
/// review or when another run works on the task. A review already answered is not an error: the
/// call goes on with the closing, so it can be sent again.
pub async fn approve_and_close(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<ApproveAndClose>,
) -> ApiResult<Json<CloseReport>> {
    approve(&state.core, &path, &body.request, body.words).await?;
    tasks::close(State(state), Path(path)).await
}

async fn approve(core: &Core, path: &TaskPath, request: &RequestId, words: Words) -> ApiResult<()> {
    let execution = {
        let runtime = core.task(&path.task)?;
        // No launch between the checks and the answer.
        let _gate = runtime.gate.lock().await;
        let board = path.board(core)?;
        let record = path.find(&board)?;
        let asking = record.executions.iter().find_map(|e| {
            let run = core.engine.state(&e.execution)?;
            let pending = run.pending.get(request)?;
            Some((e.execution.clone(), is_final_review(&run, pending)))
        });
        let Some((execution, last)) = asking else {
            return Ok(());
        };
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
        core.engine.answer_gate(
            &execution,
            request,
            HumanAnswer::Approve { comment: None },
            words.into(),
        )?;
        execution
    };
    let finished = async {
        while core.engine.open_executions().contains(&execution) {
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
