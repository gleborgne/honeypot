//! What the human does with a conversation besides writing to it: change, take back or hurry a
//! message that waits, stop the turn, change the settings, list what it offers after a `/`. The
//! same for an agent of an execution and for a free chat.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use honeypot_core::{ChatId, ExecutionId, SessionSettings, SettingsChange, SlashCommand};
use honeypot_engine::EngineError;
use serde::Deserialize;

use super::chats::{chat_spec, find};
use super::{ApiJson, execution_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .nest(
            "/executions/{execution}/sessions/{agent}",
            Router::new()
                .route(
                    "/messages/{message}",
                    patch(edit_message).delete(remove_message),
                )
                .route("/messages/{message}/now", post(send_message_now))
                .route("/turn/stop", post(stop_turn))
                .route("/settings", patch(change_settings))
                .route("/commands", get(commands)),
        )
        .nest(
            "/chats/{chat}",
            Router::new()
                .route(
                    "/messages/{message}",
                    patch(edit_chat_message).delete(remove_chat_message),
                )
                .route("/messages/{message}/now", post(send_chat_message_now))
                .route("/turn/stop", post(stop_chat_turn))
                .route("/settings", patch(change_chat_settings))
                .route("/commands", get(chat_commands)),
        )
}

#[derive(Deserialize)]
pub struct EditBody {
    text: String,
}

fn known_execution(core: &Core, execution: String) -> ApiResult<ExecutionId> {
    let id = execution_id(execution);
    match core.exec_ref(&id) {
        Some(_) => Ok(id),
        None => Err(ApiError::not_found(
            "unknown_execution",
            format!("no execution {id}"),
        )),
    }
}

// ---------------------------------------------------------------- agents

async fn edit_message(
    State(state): State<AppState>,
    Path((execution, agent, message)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<EditBody>,
) -> ApiResult<StatusCode> {
    let id = known_execution(&state.core, execution)?;
    let engine = &state.core.engine;
    engine.edit_message(&id, &agent, &message, body.text)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_message(
    State(state): State<AppState>,
    Path((execution, agent, message)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    let id = known_execution(&state.core, execution)?;
    state.core.engine.remove_message(&id, &agent, &message)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_message_now(
    State(state): State<AppState>,
    Path((execution, agent, message)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    let id = known_execution(&state.core, execution)?;
    state.core.engine.send_message_now(&id, &agent, &message)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_turn(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let id = known_execution(&state.core, execution)?;
    state.core.engine.stop_turn(&id, &agent)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn change_settings(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
    ApiJson(change): ApiJson<SettingsChange>,
) -> ApiResult<Json<SessionSettings>> {
    let core = &state.core;
    let id = known_execution(core, execution)?;
    match core.engine.change_settings(&id, &agent, &change) {
        Err(
            EngineError::UnknownExecution(_)
            | EngineError::UnknownAgent(_)
            | EngineError::AgentNotRunning(_),
        ) => {}
        changed => return Ok(Json(changed?)),
    }
    // It does not work: it takes them with its next message.
    let exec = core
        .exec_ref(&id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    let runtime = core.task(&exec.task)?;
    let _gate = runtime.gate.lock().await;
    let (engine, run) = (core.engine.clone(), id.clone());
    let settings = tokio::task::spawn_blocking(move || {
        // It may have started meanwhile.
        match engine.change_settings(&run, &agent, &change) {
            Err(
                EngineError::UnknownExecution(_)
                | EngineError::UnknownAgent(_)
                | EngineError::AgentNotRunning(_),
            ) => engine.change_settings_at_rest(&run, &exec.folder, &agent, &change),
            changed => changed,
        }
    })
    .await
    .map_err(ApiError::internal)??;
    core.forget_settled(&id);
    Ok(Json(settings))
}

/// The harness is asked each time, which takes a few seconds: the client keeps the answer.
async fn commands(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
) -> ApiResult<Json<Vec<SlashCommand>>> {
    let core = &state.core;
    let id = known_execution(core, execution)?;
    let folder = core
        .exec_ref(&id)
        .map(|run| run.folder)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    Ok(Json(
        core.engine.agent_commands(&id, &folder, &agent).await?,
    ))
}

// ---------------------------------------------------------------- chats

async fn chat_commands(
    State(state): State<AppState>,
    Path(chat): Path<String>,
) -> ApiResult<Json<Vec<SlashCommand>>> {
    let core = &state.core;
    let spec = chat_spec(core, &ChatId::from(chat))?;
    Ok(Json(core.engine.chat_commands(&spec).await?))
}

async fn edit_chat_message(
    State(state): State<AppState>,
    Path((chat, message)): Path<(String, String)>,
    ApiJson(body): ApiJson<EditBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = ChatId::from(chat);
    let (project, _) = find(core, &id)?;
    core.engine
        .edit_chat_message(&project, &id, &message, body.text)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_chat_message(
    State(state): State<AppState>,
    Path((chat, message)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = ChatId::from(chat);
    let (project, _) = find(core, &id)?;
    core.engine
        .remove_chat_message(&project, &id, &message)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_chat_message_now(
    State(state): State<AppState>,
    Path((chat, message)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let spec = chat_spec(core, &ChatId::from(chat))?;
    core.engine.send_chat_message_now(spec, &message).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_chat_turn(
    State(state): State<AppState>,
    Path(chat): Path<String>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = ChatId::from(chat);
    find(core, &id)?;
    core.engine.stop_chat_turn(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn change_chat_settings(
    State(state): State<AppState>,
    Path(chat): Path<String>,
    ApiJson(change): ApiJson<SettingsChange>,
) -> ApiResult<Json<SessionSettings>> {
    let core = &state.core;
    let spec = chat_spec(core, &ChatId::from(chat))?;
    let settings = core.engine.change_chat_settings(&spec, &change).await?;
    Ok(Json(settings))
}
