//! The result of a task, or of one of its runs: `honeypot_core::projection::ResultFacts` and
//! what the service alone knows of it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use honeypot_core::ExecutionId;
use honeypot_core::projection::{ResultDocument, ResultFacts, ResultTarget, RunResult};
use serde::{Deserialize, Serialize};

use super::documents::{ActorView, actor_view, version_text};
use super::tasks::unknown_task;
use super::{ApiQuery, task_id};
use crate::AppState;
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};
use crate::orphans;

pub fn routes() -> Router<AppState> {
    Router::new().route("/tasks/{task}/result", get(read))
}

#[derive(Debug, Default, Deserialize)]
struct ResultQuery {
    #[serde(default)]
    execution: Option<ExecutionId>,
    #[serde(default)]
    version: Option<u32>,
}

#[derive(Serialize)]
struct ResultView {
    #[serde(flatten)]
    facts: ResultFacts,
    /// Who wrote the document shown.
    author: Option<ActorView>,
    /// The version of that document the human read last.
    read_version: Option<u32>,
}

/// `GET /tasks/{t}/result[?execution=&version=]`.
async fn read(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<ResultQuery>,
) -> ApiResult<Json<ResultView>> {
    let core = Arc::clone(&state.core);
    let target = ResultTarget {
        task: task_id(task),
        execution: query.execution,
        version: query.version,
    };
    // It reads texts, and asks Git about the files nobody published.
    tokio::task::spawn_blocking(move || result(&core, target))
        .await
        .map_err(ApiError::internal)?
        .map(Json)
}

fn result(core: &Core, target: ResultTarget) -> ApiResult<ResultView> {
    let task = target.task.clone();
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    if let Some(run) = &target.execution
        && record.execution(run).is_none()
    {
        return Err(ApiError::not_found(
            "unknown_execution",
            format!("no execution {run} in task {task}"),
        ));
    }
    let runs: Vec<RunResult> = (record.executions.iter())
        .filter_map(|run| {
            core.read_exec(&run.execution, |state| RunResult::of(&run.execution, state))
        })
        .collect();
    let leading = record.leading_execution(|e| core.exec_status(e));
    let leading = leading.map(|(run, _)| run.clone());
    // Git counts the files of the whole task: they are those of a run only when it is alone.
    let humans = record.executions.iter().filter(|r| r.origin.is_none());
    let files = core.files.of(&task).filter(|_| humans.count() < 2);
    let pictures = |document: &ResultDocument| {
        version_text(core, &task, &document.name, document.version)
            .is_ok_and(|text| shows_pictures(&text))
    };
    let version = target.version;
    let state = core.task(&task)?.state();
    let mut facts = ResultFacts::of(&state, target, &runs, leading.as_ref(), files, pictures);
    if let Some(version) = version.filter(|_| facts.document.is_none()) {
        return Err(ApiError::not_found(
            "unknown_document_version",
            format!("the result has no version {version}"),
        ));
    }
    if let Some(run) = &facts.target.execution
        && core.read_exec(run, |state| state.is_finished()) == Some(true)
    {
        facts.orphans = orphans::find(core, &task, run)?;
    }
    let document = facts.document.as_ref();
    Ok(ResultView {
        author: document.map(|d| actor_view(core, &d.by)),
        read_version: document.and_then(|d| lock(&core.visit).visit().read_version(&task, &d.name)),
        facts,
    })
}

/// A Markdown image, outside code.
fn shows_pictures(text: &str) -> bool {
    let mut fenced = false;
    text.lines().any(|line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        !fenced
            && line.split("![").skip(1).any(|rest| {
                rest.split_once("](")
                    .is_some_and(|(_, to)| to.contains(')'))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_an_image_outside_code() {
        assert!(shows_pictures(
            "# Menu\n\nBefore ![before](a.png) and after"
        ));
        assert!(!shows_pictures("See [the file](a.png)"));
        assert!(!shows_pictures("```md\n![a](b.png)\n```\nDone"));
    }
}
