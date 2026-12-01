//! Agent sessions read as a chat, and human messages to them (§6 "Mode chat").
//!
//! Shared by the agents of an execution and the free chats (`chats.rs`): the message body,
//! the attachment download, and the transcript answer.

use std::path::Path as FsPath;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use honeypot_core::projection::{SessionSummary, TranscriptEntry, sessions, transcript};
use honeypot_core::{ExecutionEvent, ExecutionId};
use honeypot_engine::messages::{self, SentMessage, SessionInfo};
use honeypot_harness::{ImageInput, UserMessage};
use serde::{Deserialize, Serialize};

use super::{ApiJson, execution_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Largest message body: four 5 MB images in base64, plus the text.
pub const MESSAGE_BODY_LIMIT: usize = 32 * 1024 * 1024;

/// A message from the human: text, and images in base64.
#[derive(Deserialize)]
pub struct MessageBody {
    #[serde(default)]
    text: String,
    #[serde(default)]
    images: Vec<ImageInput>,
}

impl From<MessageBody> for UserMessage {
    fn from(body: MessageBody) -> Self {
        UserMessage {
            text: body.text,
            images: body.images,
        }
    }
}

#[derive(Serialize)]
pub struct SessionView {
    #[serde(flatten)]
    summary: SessionSummary,
    /// The running session, `null` when the agent is not running now.
    live: Option<SessionInfo>,
}

#[derive(Serialize)]
pub struct TranscriptView {
    agent: String,
    live: Option<SessionInfo>,
    entries: Vec<TranscriptEntry>,
}

fn journal(
    core: &Core,
    id: &ExecutionId,
) -> ApiResult<Vec<honeypot_core::EventEnvelope<ExecutionEvent>>> {
    let exec = core
        .exec_ref(id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    let path = core.layout.execution_events(&exec.project, id);
    Ok(honeypot_store::read_from::<ExecutionEvent>(path, 1)?)
}

/// The agents of an execution that had a session, in start order.
pub async fn list(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<Vec<SessionView>>> {
    let core = &state.core;
    let id = execution_id(execution);
    let events = journal(core, &id)?;
    Ok(Json(
        sessions(&events)
            .into_iter()
            .map(|summary| SessionView {
                live: core.engine.agent_session(&id, &summary.agent),
                summary,
            })
            .collect(),
    ))
}

/// One agent's session as a chat.
pub async fn get_transcript(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
) -> ApiResult<Json<TranscriptView>> {
    let core = &state.core;
    let id = execution_id(execution);
    let events = journal(core, &id)?;
    if !sessions(&events).iter().any(|s| s.agent == agent) {
        return Err(ApiError::not_found(
            "unknown_agent",
            format!("no session of agent {agent} in execution {id}"),
        ));
    }
    Ok(Json(TranscriptView {
        live: core.engine.agent_session(&id, &agent),
        entries: transcript(&events, &agent),
        agent,
    }))
}

/// Writes to a running agent; answered once the message is journaled (and its images stored).
pub async fn send(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
    ApiJson(body): ApiJson<MessageBody>,
) -> ApiResult<(StatusCode, Json<SentMessage>)> {
    let core = &state.core;
    let id = execution_id(execution);
    if core.exec_ref(&id).is_none() {
        return Err(ApiError::not_found(
            "unknown_execution",
            format!("no execution {id}"),
        ));
    }
    let sent = core.engine.send_message(&id, &agent, body.into())?;
    Ok((StatusCode::CREATED, Json(sent)))
}

/// An image of a human message, from an `attachments/` folder of the data folder.
pub fn attachment_response(dir: &FsPath, file: &str) -> ApiResult<Response> {
    let media_type = messages::media_type_of(file)
        .filter(|_| messages::is_attachment_name(file))
        .ok_or_else(|| {
            ApiError::not_found("unknown_attachment", format!("no attachment {file}"))
        })?;
    let bytes = std::fs::read(dir.join(file)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            ApiError::not_found("unknown_attachment", format!("no attachment {file}"))
        }
        _ => ApiError::internal(e),
    })?;
    let mut response = bytes.into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
    Ok(response)
}

pub async fn attachment(
    State(state): State<AppState>,
    Path((execution, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let core = &state.core;
    let id = execution_id(execution);
    let exec = core
        .exec_ref(&id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    attachment_response(
        &core.layout.execution_attachments(&exec.project, &id),
        &file,
    )
}
