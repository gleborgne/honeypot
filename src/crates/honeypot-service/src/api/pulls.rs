//! The pull requests of a project (spec §7). The work is in [`crate::pulls`].

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use honeypot_core::projection::TaskRecord;
use honeypot_core::pull_request::{ProjectPulls, PullRules};
use honeypot_harness::UserMessage;
use serde::Deserialize;

use super::afterword::{last_in_charge, write_to};
use super::thread::{open_question, recipient};
use super::{ApiJson, project_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use crate::{AppState, pulls};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/projects/{project}/pulls", get(list))
        .route("/projects/{project}/pulls/refresh", post(refresh))
        .route("/projects/{project}/pulls/rules", put(set_rules))
        .route("/projects/{project}/pulls/repair", post(repair))
}

async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ProjectPulls>> {
    let project = project_id(project);
    state.core.project(&project)?;
    Ok(Json(pulls::read(&state.core, &project)?))
}

/// Asks the site now rather than at the next turn.
async fn refresh(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ProjectPulls>> {
    let project = project_id(project);
    state.core.project(&project)?;
    pulls::refresh(&state.core, &project).await?;
    Ok(Json(pulls::read(&state.core, &project)?))
}

async fn set_rules(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(rules): ApiJson<PullRules>,
) -> ApiResult<StatusCode> {
    let project = project_id(project);
    state.core.project(&project)?;
    pulls::set_rules(&state.core, &project, rules)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PullUrl {
    url: String,
}

async fn repair(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<PullUrl>,
) -> ApiResult<StatusCode> {
    let project = project_id(project);
    state.core.project(&project)?;
    pulls::repair(&state.core, &project, &body.url).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Writes to the agent that answers for these runs, at the end of its turn. An agent that waits
/// for an answer of the user is left alone: the text would answer its question.
pub(crate) async fn write_about_pull(
    core: &Core,
    record: &TaskRecord,
    text: String,
) -> ApiResult<()> {
    let to = recipient(core, record)
        .or_else(|| last_in_charge(core, record))
        .ok_or_else(|| ApiError::conflict("nobody_to_write_to", "no agent worked on the task"))?;
    if open_question(core, &to, None).is_some() {
        return Err(ApiError::conflict(
            "agent_waits_for_you",
            "the agent waits for an answer of the user",
        ));
    }
    let message = UserMessage {
        text,
        images: Vec::new(),
    };
    write_to(core, &to.execution, &to.agent, message, true).await?;
    Ok(())
}
