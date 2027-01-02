//! `GET /api/v1/events`: live stream of the engine events and of the journal changes.
//!
//! Query: `execution`, `task` and `project` filter the stream, `since` (with
//! `execution`) replays the durable events of that execution from a sequence number,
//! `task_since` (with `task`) and `project_since` (with `project`) do the same for the
//! task and project journals. Live events already covered by the catch-up are not sent
//! twice.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::Response;
use honeypot_api::changes::Change;
use honeypot_core::{
    ChatId, ExecutionEvent, ExecutionId, ProjectEvent, ProjectId, TaskEvent, TaskId,
};
use honeypot_engine::EngineEvent;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;

use super::ApiQuery;
use crate::AppState;
use crate::auth::check_origin;
use crate::core::{Core, Frame, scope};
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct WsQuery {
    #[serde(default)]
    compact: bool,
    execution: Option<String>,
    /// Only the events of this task and of its executions.
    task: Option<String>,
    project: Option<String>,
    /// Only the events of this free chat.
    chat: Option<String>,
    since: Option<u64>,
    task_since: Option<u64>,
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
    let task = q.task.map(TaskId::from);
    if let Some(id) = &task {
        core.task(id)?;
    }
    let filter = Filter {
        compact: q.compact,
        execution,
        task,
        project,
        chat: q.chat.map(ChatId::from),
        since: q.since,
        task_since: q.task_since,
        project_since: q.project_since,
    };
    Ok(upgrade.on_upgrade(move |socket| stream(socket, core, filter)))
}

struct Filter {
    compact: bool,
    execution: Option<ExecutionId>,
    task: Option<TaskId>,
    project: Option<ProjectId>,
    chat: Option<ChatId>,
    since: Option<u64>,
    task_since: Option<u64>,
    project_since: Option<u64>,
}

/// Cache clients need only what it touches. Leave full events available to journal readers.
async fn notify(socket: &mut WebSocket, change: &Change) -> bool {
    #[derive(serde::Serialize)]
    struct Changed<'a> {
        r#type: &'static str,
        #[serde(flatten)]
        change: &'a Change,
    }
    let frame = Changed {
        r#type: "changed",
        change,
    };
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        send_json(socket, &frame),
    )
    .await
    .unwrap_or(false)
}

async fn send_json(socket: &mut WebSocket, value: &impl serde::Serialize) -> bool {
    match serde_json::to_string(value) {
        Ok(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => true,
    }
}

// Hold the permit across the blocking read AND delivery to a potentially slow
// client. Cancellation of the async task must not uncap pending blocking reads.
static REPLAYS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

async fn replay<T: Send + 'static>(
    read: impl FnOnce() -> Result<Vec<T>, honeypot_store::StoreError> + Send + 'static,
) -> Option<(tokio::sync::SemaphorePermit<'static>, Vec<T>)> {
    let permit = REPLAYS.acquire().await.ok()?;
    tokio::task::spawn_blocking(move || read().ok().map(|events| (permit, events)))
        .await
        .ok()
        .flatten()
}

async fn send_replay(socket: &mut WebSocket, value: &impl serde::Serialize) -> bool {
    tokio::time::timeout(std::time::Duration::from_secs(30), send_json(socket, value))
        .await
        .unwrap_or(false)
}

fn seq_of(envelope: &serde_json::Value) -> u64 {
    envelope.get("seq").and_then(|s| s.as_u64()).unwrap_or(0)
}

async fn stream(mut socket: WebSocket, core: Arc<Core>, filter: Filter) {
    // Subscribe before reading the journals: nothing falls between the two.
    let mut engine_rx = core.engine.subscribe();
    let mut frames_rx = core.subscribe_live();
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

    // Last durable seq already sent, per execution / for the task and project journals.
    let mut sent_exec: HashMap<ExecutionId, u64> = HashMap::new();
    let mut sent_task: u64 = 0;
    let mut sent_project: u64 = 0;

    if let (Some(id), Some(since)) = (&filter.execution, filter.since)
        && let Some(exec) = core.exec_ref(id)
    {
        let path = exec.folder.run_events(id);
        let read = replay(move || honeypot_store::read_from::<ExecutionEvent>(path, since)).await;
        if let Some((_permit, events)) = read {
            for envelope in events {
                sent_exec.insert(id.clone(), envelope.seq);
                let event = EngineEvent::Journal {
                    execution: id.clone(),
                    envelope,
                };
                if !send_replay(&mut socket, &event).await {
                    return;
                }
            }
        }
    }
    if let (Some(task), Some(since)) = (&filter.task, filter.task_since)
        && let Ok(runtime) = core.task(task)
    {
        let path = runtime.folder.events();
        let read = replay(move || honeypot_store::read_from::<TaskEvent>(path, since)).await;
        if let Some((_permit, events)) = read {
            let projects = core.covered_projects(task);
            for envelope in events {
                sent_task = sent_task.max(envelope.seq);
                let frame = Frame::TaskEvent {
                    task: task.clone(),
                    projects: projects.clone(),
                    envelope: serde_json::to_value(&envelope).unwrap_or_default(),
                };
                if !send_replay(&mut socket, &frame).await {
                    return;
                }
            }
        }
    }
    if let (Some(project), Some(since)) = (&filter.project, filter.project_since) {
        let path = core.layout.project_events(project);
        let read = replay(move || honeypot_store::read_from::<ProjectEvent>(path, since)).await;
        if let Some((_permit, events)) = read {
            for envelope in events {
                sent_project = sent_project.max(envelope.seq);
                let value = serde_json::to_value(&envelope).unwrap_or_default();
                let frame = Frame::ProjectEvent {
                    project: project.clone(),
                    envelope: value,
                };
                if !send_replay(&mut socket, &frame).await {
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
                    if filter.compact {
                        let Some(change) = scope::of_engine(&core, &event) else { continue };
                        if !notify(&mut socket, &change).await { break; }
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
                Ok(live) => {
                    let frame = live.frame.as_ref();
                    if !wanted_frame(&filter, frame) {
                        continue;
                    }
                    if filter.compact {
                        let Some(change) = scope::of_frame(frame) else { continue };
                        if !notify(&mut socket, &change).await { break; }
                        continue;
                    }
                    if let Frame::ProjectEvent { envelope, .. } = frame {
                        let seq = seq_of(envelope);
                        if seq <= sent_project && filter.project_since.is_some() {
                            continue;
                        }
                        sent_project = sent_project.max(seq);
                    }
                    if let Frame::TaskEvent { envelope, .. } = frame
                        && filter.task_since.is_some()
                        && filter.task.is_some()
                    {
                        let seq = seq_of(envelope);
                        if seq <= sent_task {
                            continue;
                        }
                        sent_task = seq;
                    }
                    if let Some(text) = live.text() && socket.send(Message::Text(text)).await.is_err() {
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
    if let Some(task) = &filter.task {
        return core.exec_ref(id).is_some_and(|e| e.task == *task);
    }
    if let Some(project) = &filter.project {
        return core.exec_ref(id).is_some_and(|e| e.project == *project);
    }
    true
}

fn wanted_frame(filter: &Filter, frame: &Frame) -> bool {
    match frame {
        Frame::ProjectEvent { project, .. } => {
            filter.chat.is_none()
                && filter.task.is_none()
                && filter.project.as_ref().is_none_or(|p| p == project)
        }
        Frame::TaskEvent { task, projects, .. } | Frame::TaskDeleted { task, projects } => {
            filter.chat.is_none()
                && filter.task.as_ref().is_none_or(|t| t == task)
                && filter.project.as_ref().is_none_or(|p| projects.contains(p))
        }
        Frame::ChatEvent { project, chat, .. } | Frame::ChatTyped { project, chat } => {
            filter.execution.is_none()
                && filter.task.is_none()
                && filter.project.as_ref().is_none_or(|p| p == project)
                && filter.chat.as_ref().is_none_or(|c| c == chat)
        }
        _ => true,
    }
}

#[tokio::test]
async fn slow_replays_keep_their_permits_until_delivery_ends() {
    let mut clients = Vec::new();
    for n in 0..8 {
        clients.push(tokio::spawn(replay(move || Ok(vec![n]))));
    }
    let mut held = Vec::new();
    while !clients.is_empty() {
        let (client, _, remaining) = futures_util::future::select_all(clients).await;
        clients = remaining;
        held.push(client.unwrap().unwrap());
        if held.len() == 2 {
            assert_eq!(REPLAYS.available_permits(), 0);
            drop(held.remove(0));
        }
    }
    drop(held);
    assert_eq!(REPLAYS.available_permits(), 2);
}
