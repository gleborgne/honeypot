//! `GET /api/v1/events`: live stream of the engine events and of the journal changes.
//!
//! Query: `execution` and `project` filter the stream, `since` (with `execution`)
//! replays the durable events of that execution from a sequence number, and
//! `project_since` (with `project`) does the same for the project journal. Live
//! events already covered by the catch-up are not sent twice.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::Response;
use honeypot_core::{ChatId, ExecutionEvent, ExecutionId, ProjectEvent, ProjectId};
use honeypot_engine::EngineEvent;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;

use super::ApiQuery;
use crate::AppState;
use crate::auth::check_origin;
use crate::core::{Core, Frame};
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct WsQuery {
    execution: Option<String>,
    project: Option<String>,
    /// Only the events of this free chat.
    chat: Option<String>,
    since: Option<u64>,
    project_since: Option<u64>,
    /// Consumed by the authentication middleware.
    #[allow(dead_code)]
    token: Option<String>,
}

pub async fn events(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(q): ApiQuery<WsQuery>,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    check_origin(&headers)?;
    let core = Arc::clone(&state.core);
    let execution = q.execution.map(ExecutionId::from);
    let mut project = q.project.map(ProjectId::from);
    if let Some(id) = &execution {
        let exec = core.exec_ref(id).ok_or_else(|| {
            ApiError::not_found("unknown_execution", format!("no execution {id}"))
        })?;
        project.get_or_insert(exec.project);
    }
    if let Some(id) = &project {
        core.project(id)?;
    }
    let filter = Filter {
        execution,
        project,
        chat: q.chat.map(ChatId::from),
        since: q.since,
        project_since: q.project_since,
    };
    Ok(upgrade.on_upgrade(move |socket| stream(socket, core, filter)))
}

struct Filter {
    execution: Option<ExecutionId>,
    project: Option<ProjectId>,
    chat: Option<ChatId>,
    since: Option<u64>,
    project_since: Option<u64>,
}

async fn send_json(socket: &mut WebSocket, value: &impl serde::Serialize) -> bool {
    match serde_json::to_string(value) {
        Ok(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => true,
    }
}

fn seq_of(envelope: &serde_json::Value) -> u64 {
    envelope.get("seq").and_then(|s| s.as_u64()).unwrap_or(0)
}

async fn stream(mut socket: WebSocket, core: Arc<Core>, filter: Filter) {
    // Subscribe before reading the journals: nothing falls between the two.
    let mut engine_rx = core.engine.subscribe();
    let mut frames_rx = core.subscribe_frames();
    let mut stop = core.subscribe_shutdown();

    if !send_json(
        &mut socket,
        &Frame::Hello {
            version: env!("CARGO_PKG_VERSION"),
        },
    )
    .await
    {
        return;
    }

    // Last durable seq already sent, per execution / for the project journal.
    let mut sent_exec: HashMap<ExecutionId, u64> = HashMap::new();
    let mut sent_project: u64 = 0;

    if let (Some(id), Some(since)) = (&filter.execution, filter.since)
        && let Some(exec) = core.exec_ref(id)
    {
        let path = core.layout.execution_events(&exec.project, id);
        let read = tokio::task::spawn_blocking(move || {
            honeypot_store::read_from::<ExecutionEvent>(path, since)
        })
        .await;
        if let Ok(Ok(events)) = read {
            for envelope in events {
                sent_exec.insert(id.clone(), envelope.seq);
                let event = EngineEvent::Journal {
                    execution: id.clone(),
                    envelope,
                };
                if !send_json(&mut socket, &event).await {
                    return;
                }
            }
        }
    }
    if let (Some(project), Some(since)) = (&filter.project, filter.project_since) {
        let path = core.layout.project_events(project);
        let read = tokio::task::spawn_blocking(move || {
            honeypot_store::read_from::<ProjectEvent>(path, since)
        })
        .await;
        if let Ok(Ok(events)) = read {
            for envelope in events {
                sent_project = sent_project.max(envelope.seq);
                let value = serde_json::to_value(&envelope).unwrap_or_default();
                let frame = Frame::ProjectEvent {
                    project: project.clone(),
                    envelope: value,
                };
                if !send_json(&mut socket, &frame).await {
                    return;
                }
            }
        }
    }

    loop {
        tokio::select! {
            _ = stop.changed() => break,
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Ping(payload))) => {
                    if socket.send(Message::Pong(payload)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(_)) => {}
            },
            event = engine_rx.recv() => match event {
                Ok(event) => {
                    if !wanted_engine(&core, &filter, &event) {
                        continue;
                    }
                    if let EngineEvent::Journal { execution, envelope } = &event {
                        let last = sent_exec.entry(execution.clone()).or_insert(0);
                        if envelope.seq <= *last {
                            continue;
                        }
                        *last = envelope.seq;
                    }
                    if !send_json(&mut socket, &event).await {
                        break;
                    }
                }
                Err(RecvError::Lagged(skipped)) => {
                    if !send_json(&mut socket, &Frame::Lagged { skipped }).await {
                        break;
                    }
                }
                Err(RecvError::Closed) => break,
            },
            frame = frames_rx.recv() => match frame {
                Ok(frame) => {
                    if !wanted_frame(&filter, &frame) {
                        continue;
                    }
                    if let Frame::ProjectEvent { envelope, .. } = &*frame {
                        let seq = seq_of(envelope);
                        if seq <= sent_project && filter.project_since.is_some() {
                            continue;
                        }
                        sent_project = sent_project.max(seq);
                    }
                    if !send_json(&mut socket, &*frame).await {
                        break;
                    }
                }
                Err(RecvError::Lagged(skipped)) => {
                    if !send_json(&mut socket, &Frame::Lagged { skipped }).await {
                        break;
                    }
                }
                Err(RecvError::Closed) => break,
            },
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}

fn wanted_engine(core: &Core, filter: &Filter, event: &EngineEvent) -> bool {
    if filter.chat.is_some() {
        return false;
    }
    let id = event.execution();
    if let Some(wanted) = &filter.execution {
        return wanted == id;
    }
    if let Some(project) = &filter.project {
        return core.exec_ref(id).is_some_and(|e| e.project == *project);
    }
    true
}

fn wanted_frame(filter: &Filter, frame: &Frame) -> bool {
    match frame {
        Frame::ProjectEvent { project, .. } => {
            filter.chat.is_none() && filter.project.as_ref().is_none_or(|p| p == project)
        }
        Frame::ChatEvent { project, chat, .. } => {
            filter.execution.is_none()
                && filter.project.as_ref().is_none_or(|p| p == project)
                && filter.chat.as_ref().is_none_or(|c| c == chat)
        }
        // Shown under the parent task and in the workstream's own project.
        Frame::WorkstreamChanged {
            parent_project,
            project,
            ..
        } => {
            filter.chat.is_none()
                && filter
                    .project
                    .as_ref()
                    .is_none_or(|p| p == parent_project || p == project)
        }
        _ => true,
    }
}
