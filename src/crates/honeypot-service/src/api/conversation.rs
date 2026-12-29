//! What the human does with a conversation besides writing to it: change, take back or hurry a
//! message that waits, stop the turn, change the settings, list what it offers after a `/`. The
//! same for an agent of an execution and for a free chat.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use honeypot_core::{AgentRef, ChatId, ExecutionId, SessionSettings, SettingsChange, SlashCommand};
use honeypot_engine::EngineError;
use honeypot_store::TaskLayout;
use serde::Deserialize;

use super::accounts::known_account;
use super::chats::{chat_spec, find};
use super::{ApiJson, execution_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/executions/{execution}/account", post(switch_account))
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
                .route("/name", put(rename_agent))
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
                .route("/account", post(switch_chat_account))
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
    super::documents::check_no_answer(&state.core, &id, &message)?;
    super::points::check_no_points(&state.core, &id, &message)?;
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
    let from = AgentRef {
        execution: id,
        agent,
    };
    super::documents::undiscussed(&state.core, &from, &message)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_message_now(
    State(state): State<AppState>,
    Path((execution, agent, message)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    let id = known_execution(&state.core, execution)?;
    state.core.engine.send_message_now(&id, &agent, &message)?;
    state.core.wake_task_of(&id);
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

#[derive(Deserialize)]
pub struct NameBody {
    name: String,
}

/// Answers the name kept: one short line.
async fn rename_agent(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
    ApiJson(body): ApiJson<NameBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let core = &state.core;
    let id = known_execution(core, execution)?;
    let exec = core
        .exec_ref(&id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    let runtime = core.task(&exec.task)?;
    let _gate = runtime.gate.lock().await;
    let (engine, run) = (core.engine.clone(), id.clone());
    let name = tokio::task::spawn_blocking(move || {
        engine.rename_agent(&run, &exec.folder, &agent, &body.name)
    })
    .await
    .map_err(ApiError::internal)??;
    core.forget_settled(&id);
    Ok(Json(serde_json::json!({ "name": name })))
}

#[derive(Deserialize)]
pub struct AccountBody {
    /// The quota of the account to go on under: `claude`, `claude/work`.
    to: String,
}

/// The agents of the harness go on under another account, each at the end of its turn.
async fn switch_account(
    State(state): State<AppState>,
    Path(execution): Path<String>,
    ApiJson(body): ApiJson<AccountBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = known_execution(core, execution)?;
    let to = known_account(core, &body.to)?;
    let folder = run_folder(core, &id)?;
    let (engine, run) = (core.engine.clone(), id.clone());
    tokio::task::spawn_blocking(move || engine.switch_account(&run, &folder, &to))
        .await
        .map_err(ApiError::internal)??;
    core.forget_settled(&id);
    Ok(StatusCode::NO_CONTENT)
}

fn run_folder(core: &Core, id: &ExecutionId) -> ApiResult<TaskLayout> {
    core.exec_ref(id)
        .map(|run| run.folder)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))
}

/// The harness is asked each time, which takes a few seconds: the client keeps the answer.
async fn commands(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
) -> ApiResult<Json<Vec<SlashCommand>>> {
    let core = &state.core;
    let id = known_execution(core, execution)?;
    let folder = run_folder(core, &id)?;
    Ok(Json(
        core.engine.agent_commands(&id, &folder, &agent).await?,
    ))
}

// ---------------------------------------------------------------- chats

async fn switch_chat_account(
    State(state): State<AppState>,
    Path(chat): Path<String>,
    ApiJson(body): ApiJson<AccountBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let spec = chat_spec(core, &ChatId::from(chat))?;
    let to = known_account(core, &body.to)?;
    if to.harness != spec.agent.harness {
        return Err(ApiError::invalid(
            "invalid_setting",
            format!("the chat runs on {}", spec.agent.harness),
        ));
    }
    core.engine.switch_chat_account(spec, &to).await?;
    Ok(StatusCode::NO_CONTENT)
}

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
