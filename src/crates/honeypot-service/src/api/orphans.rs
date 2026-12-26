//! "Publish in the task?": the files the agents left unpublished (`crate::orphans`).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_core::{ExecutionId, TaskId};
use honeypot_engine::Published;
use serde::Deserialize;

use super::tasks::unknown_task;
use super::{ApiJson, ApiQuery, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use crate::orphans;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/orphans", get(list))
        .route("/tasks/{task}/orphans/publish", post(publish))
        .route("/tasks/{task}/orphans/ignore", post(ignore))
}

#[derive(Debug, Default, Deserialize)]
struct RunQuery {
    #[serde(default)]
    execution: Option<ExecutionId>,
}

#[derive(Debug, Deserialize)]
struct OrphanBody {
    path: String,
    /// The run whose result shows it; absent: the one that says where the task stands.
    #[serde(default)]
    execution: Option<ExecutionId>,
}

/// `GET /tasks/{t}/orphans[?execution=]`.
async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<RunQuery>,
) -> ApiResult<Json<Vec<String>>> {
    with_run(
        &state.core,
        task_id(task),
        query.execution,
        |core, task, run| run.map_or_else(|| Ok(Vec::new()), |run| orphans::find(core, task, run)),
    )
    .await
    .map(Json)
}

/// `POST /tasks/{t}/orphans/publish`: a copy becomes a document of the task.
async fn publish(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<OrphanBody>,
) -> ApiResult<(StatusCode, Json<Published>)> {
    let path = body.path;
    with_run(
        &state.core,
        task_id(task),
        body.execution,
        move |core, task, run| {
            orphans::publish(core, task, run.ok_or_else(|| never_worked(task))?, &path)
        },
    )
    .await
    .map(|published| (StatusCode::CREATED, Json(published)))
}

/// `POST /tasks/{t}/orphans/ignore`: it is not proposed again.
async fn ignore(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<OrphanBody>,
) -> ApiResult<StatusCode> {
    let path = body.path;
    with_run(
        &state.core,
        task_id(task),
        body.execution,
        move |core, task, run| {
            orphans::ignore(core, task, run.ok_or_else(|| never_worked(task))?, &path)
        },
    )
    .await
    .map(|()| StatusCode::NO_CONTENT)
}

fn never_worked(task: &TaskId) -> ApiError {
    ApiError::not_found(
        "unknown_orphan",
        format!("no agent worked on the task {task}"),
    )
}

/// Files and Git: away from the threads that answer.
async fn with_run<T: Send + 'static>(
    core: &Arc<Core>,
    task: TaskId,
    execution: Option<ExecutionId>,
    f: impl FnOnce(&Core, &TaskId, Option<&ExecutionId>) -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let core = Arc::clone(core);
    let work = tokio::task::spawn_blocking(move || {
        let run = {
            let board = core.board();
            let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
            match execution {
                Some(run) if record.execution(&run).is_none() => {
                    return Err(ApiError::not_found(
                        "unknown_execution",
                        format!("no execution {run} in task {task}"),
                    ));
                }
                Some(run) => Some(run),
                None => record
                    .leading_execution(|e| core.exec_status(e))
                    .map(|(run, _)| run.clone()),
            }
        };
        f(&core, &task, run.as_ref())
    });
    work.await.map_err(ApiError::internal)?
}
