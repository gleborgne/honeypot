//! Free chats (§9): create, list, read as a chat, write to, answer their permissions.
//!
//! The chat itself is journaled in the project journal (`ChatCreated`: harness and model
//! fixed at creation); its conversation in `chats/<id>/events.jsonl`, written by the engine.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use honeypot_config::ResolveError;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::{ChatRecord, TranscriptEntry, transcript};
use honeypot_core::{
    ChatId, EventEnvelope, ExecutionEvent, HarnessKind, PermissionDecision, ProjectEvent,
    ProjectId, RequestId,
};
use honeypot_engine::chat::{CHAT_AGENT, ChatSpec, default_chat_agent};
use honeypot_engine::messages::{Sending, SentMessage, SessionInfo};
use honeypot_harness::UserMessage;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::receipts::{Before, once};
use super::sessions::{Conversation, MessageBody, Recorded, attachment_response, being_written};
use super::{ApiJson, answered, project_conversation, project_id};
use crate::AppState;
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};

#[derive(Serialize)]
pub struct ChatView {
    id: ChatId,
    project: ProjectId,
    harness: HarnessKind,
    model: Option<String>,
    /// Agent definition (`chat` by default).
    agent: String,
    title: Option<String>,
    created_at: Timestamp,
    last_activity: Timestamp,
    /// Agent and human messages.
    messages: usize,
    #[serde(flatten)]
    conversation: Conversation,
    /// The running session, `null` when it is stopped (the next message resumes it).
    live: Option<SessionInfo>,
    /// Permissions its agent waits for.
    pending_permissions: usize,
    /// Those, by id: the agent took the others back, whatever its journal says.
    waiting_requests: Vec<RequestId>,
}

#[derive(Serialize)]
pub struct ChatDetailView {
    #[serde(flatten)]
    chat: ChatView,
    /// The project's home folder, where the chat agent works.
    home: PathBuf,
    entries: Vec<TranscriptEntry>,
}

fn chat_journal(
    core: &Core,
    project: &ProjectId,
    chat: &ChatId,
) -> Arc<Vec<EventEnvelope<ExecutionEvent>>> {
    let path = core.layout.chat_events(project, chat);
    core.run_events(&path).unwrap_or_default()
}

/// What a list of chats shows of the journal of one of them.
#[derive(Debug, Default)]
pub(crate) struct ChatDigest {
    messages: usize,
    first_words: Option<String>,
    last: Option<Timestamp>,
    recorded: Recorded,
}

impl ChatDigest {
    fn of(events: &[EventEnvelope<ExecutionEvent>]) -> Self {
        let messages = events.iter().filter(|e| {
            matches!(
                e.event,
                ExecutionEvent::AgentMessage { .. } | ExecutionEvent::HumanMessage { .. }
            )
        });
        Self {
            messages: messages.count(),
            first_words: first_words(events),
            last: events.last().map(|e| e.ts),
            recorded: Recorded::of(events, CHAT_AGENT),
        }
    }
}

/// The digest of a chat. Its journal is read again only when it grew: it holds every tool call,
/// and the lists are read at each event of anything.
fn chat_digest(core: &Core, project: &ProjectId, chat: &ChatId) -> Arc<ChatDigest> {
    let path = core.layout.chat_events(project, chat);
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    if let Some((_, digest)) = lock(&core.chat_digests)
        .get(chat)
        .filter(|(known, _)| *known == size)
    {
        return Arc::clone(digest);
    }
    let digest = Arc::new(ChatDigest::of(&chat_journal(core, project, chat)));
    lock(&core.chat_digests).insert(chat.clone(), (size, Arc::clone(&digest)));
    digest
}

fn chat_view(
    core: &Core,
    project: &ProjectId,
    id: &ChatId,
    record: &ChatRecord,
    digest: &ChatDigest,
) -> ChatView {
    let waiting = core.engine.chat_waiting(id);
    ChatView {
        id: id.clone(),
        project: project.clone(),
        harness: record.harness,
        model: record.model.clone(),
        agent: record
            .agent
            .clone()
            .unwrap_or_else(|| CHAT_AGENT.to_owned()),
        title: (record.title.clone()).or_else(|| digest.first_words.clone()),
        created_at: record.created_at,
        last_activity: digest.last.unwrap_or(record.created_at),
        messages: digest.messages,
        conversation: Conversation::from_recorded(core, record.harness, &digest.recorded),
        pending_permissions: waiting.len(),
        waiting_requests: waiting,
        live: core.engine.chat_session(id),
    }
}

/// Longest title taken from the first message of an untitled chat, in characters.
const TITLE_CHARS: usize = 60;

/// The title of an untitled chat: the first line of its first human message.
fn first_words(events: &[EventEnvelope<ExecutionEvent>]) -> Option<String> {
    events.iter().find_map(|e| match &e.event {
        ExecutionEvent::HumanMessage { text, .. } => {
            let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
            let mut title: String = line.chars().take(TITLE_CHARS).collect();
            if line.chars().count() > TITLE_CHARS {
                title.push('…');
            }
            Some(title)
        }
        _ => None,
    })
}

/// The project and record of a chat.
pub(super) fn find(core: &Core, chat: &ChatId) -> ApiResult<(ProjectId, ChatRecord)> {
    for project in core.project_ids() {
        if let Ok(state) = core.project_state(&project)
            && let Some(record) = state.chats.get(chat)
        {
            return Ok((project, record.clone()));
        }
    }
    Err(ApiError::not_found(
        "unknown_chat",
        format!("no chat {chat}"),
    ))
}

/// The chat agent of a project: `name` from the root folder, or the default one.
fn chat_agent(core: &Core, project: &ProjectId, name: &str) -> ApiResult<Option<ResolvedAgent>> {
    honeypot_config::resolve_agent(&core.catalog(), project.as_str(), name).map_err(|e| match &e {
        ResolveError::UnknownProject(_) => {
            ApiError::not_found("unknown_project", e.message_in("en"))
        }
        _ => ApiError::invalid("invalid_agent", e.message_in("en")),
    })
}

pub async fn waiting(State(state): State<AppState>) -> ApiResult<Json<usize>> {
    super::thread::journal_read(move || {
        let core = &state.core;
        let mut count = 0;
        for project in core.project_ids() {
            let Ok(project_state) = core.project_state(&project) else {
                continue;
            };
            let talk = project_conversation::chat_of(core, &project);
            count += project_state
                .chats
                .keys()
                .filter(|id| {
                    talk.as_ref() != Some(*id)
                        && !core.engine.chat_waiting(id).is_empty()
                        && core.engine.chat_session(id).is_some()
                })
                .count();
        }
        Ok(Json(count))
    })
    .await
}

pub async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<Vec<ChatView>>> {
    super::thread::journal_read(move || {
        let core = &state.core;
        let project = project_id(project);
        let pstate = core.project_state(&project)?;
        let talk = project_conversation::chat_of(core, &project);
        let mut chats: Vec<ChatView> = pstate
            .chats
            .iter()
            // It has its own place, in the sheet of the project.
            .filter(|(id, _)| talk.as_ref() != Some(*id))
            .map(|(id, record)| {
                chat_view(core, &project, id, record, &chat_digest(core, &project, id))
            })
            .collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.last_activity));
        Ok(Json(chats))
    })
    .await
}

#[derive(Deserialize, Default)]
pub struct CreateBody {
    /// Default: the harness of the chat agent.
    #[serde(default)]
    pub(super) harness: Option<HarnessKind>,
    #[serde(default)]
    model: Option<String>,
    /// Agent definition; default `chat`.
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    title: Option<String>,
}

pub async fn create(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<CreateBody>,
) -> ApiResult<(StatusCode, Json<ChatView>)> {
    let (core, project) = (&state.core, project_id(project));
    let (id, record) = open(core, &project, body)?;
    let view = chat_view(core, &project, &id, &record, &ChatDigest::default());
    Ok((StatusCode::CREATED, Json(view)))
}

/// Opens a chat: nothing starts before its first message.
pub(super) fn open(
    core: &Core,
    project: &ProjectId,
    body: CreateBody,
) -> ApiResult<(ChatId, ChatRecord)> {
    core.project(project)?;
    let name = body.agent.clone().unwrap_or_else(|| CHAT_AGENT.to_owned());
    let agent = chat_agent(core, project, &name)?;
    if agent.is_none() && body.agent.is_some() {
        return Err(ApiError::not_found(
            "unknown_agent",
            format!("no agent {name} in project {project}"),
        ));
    }
    let harness = body
        .harness
        .or(agent.as_ref().map(|a| a.harness))
        .ok_or_else(|| {
            ApiError::invalid(
                "harness_required",
                "no `chat` agent is defined: choose a harness",
            )
        })?;
    let model = body
        .model
        .clone()
        // The name of a model means nothing to another harness.
        .or_else(|| {
            let agent = agent.as_ref().filter(|a| a.harness == harness);
            agent.and_then(|a| a.model.clone())
        });
    let id = ChatId::new();
    let title = body.title.filter(|t| !t.trim().is_empty());
    let envelope = core.append_project(
        project,
        ProjectEvent::ChatCreated {
            chat: id.clone(),
            harness,
            model: model.clone(),
            agent: body.agent,
            title: title.clone(),
        },
    )?;
    let record = ChatRecord {
        harness,
        model,
        created_at: envelope.ts,
        agent: Some(name),
        title,
    };
    Ok((id, record))
}

pub async fn get(
    State(state): State<AppState>,
    Path(chat): Path<String>,
) -> ApiResult<Json<ChatDetailView>> {
    super::thread::journal_read(move || {
        let core = &state.core;
        let id = ChatId::from(chat);
        let (project, record) = find(core, &id)?;
        // Before the journal: a message that ends meanwhile is found there.
        let typed = core.engine.chat_typed(&id);
        let events = chat_journal(core, &project, &id);
        let mut entries = transcript(&events, CHAT_AGENT);
        entries.extend(being_written(typed, &entries));
        let home = core
            .catalog()
            .projects
            .get(project.as_str())
            .map(|p| p.home_dir.clone())
            .unwrap_or_default();
        Ok(Json(ChatDetailView {
            chat: chat_view(core, &project, &id, &record, &ChatDigest::of(&events)),
            home,
            entries,
        }))
    })
    .await
}

/// What the engine needs to run a chat.
pub(super) fn chat_spec(core: &Core, id: &ChatId) -> ApiResult<ChatSpec> {
    let (project, record) = find(core, id)?;
    let catalog = core.catalog();
    let entry = catalog.projects.get(project.as_str()).ok_or_else(|| {
        ApiError::not_found(
            "unknown_project",
            format!("project {project} is not in the root folder"),
        )
    })?;
    let name = record
        .agent
        .clone()
        .unwrap_or_else(|| CHAT_AGENT.to_owned());
    // Harness and model stay those of the creation (§9).
    let mut agent = chat_agent(core, &project, &name)?
        .unwrap_or_else(|| default_chat_agent(record.harness, record.model.clone()));
    if agent.harness != record.harness {
        agent.fallback = None;
    }
    agent.harness = record.harness;
    agent.model = record.model.clone();
    let read_only = project_conversation::chat_of(core, &project).as_ref() == Some(id);
    if read_only {
        project_conversation::prepare(&mut agent);
    }
    Ok(ChatSpec {
        read_only,
        project,
        chat: id.clone(),
        home: entry.home_dir.clone(),
        repos: entry
            .config
            .value
            .repos
            .iter()
            .map(|r| PathBuf::from(&r.path))
            .collect(),
        agent,
    })
}

/// Writes to a chat; starts (or resumes) its session when it is not running.
pub async fn send(
    State(state): State<AppState>,
    Path(chat): Path<String>,
    ApiJson(body): ApiJson<MessageBody>,
) -> ApiResult<(StatusCode, Json<SentMessage>)> {
    let core = Arc::clone(&state.core);
    let key = body.id.clone();
    let sent = once(&state.core, key, |id| async move {
        let spec = chat_spec(&core, &ChatId::from(chat))?;
        let sending = Sending {
            hold: body.hold,
            id,
        };
        let message: UserMessage = body.into();
        if let Some(id) = &sending.id
            && let Some(before) = Before::of_chat(&core, &spec.project, &spec.chat, id)?
        {
            before.check(None, &message)?;
            if !before.unread {
                return Ok(SentMessage {
                    id: id.clone(),
                    delivery: before.delivery,
                    attachments: before.attachments,
                });
            }
        }
        let sent = core.engine.send_chat_message(spec, message, sending).await;
        Ok(sent?)
    });
    Ok((StatusCode::CREATED, Json(sent.await?)))
}

/// At service start: the chats that waited for a sign-in wait for it again, or go on if it
/// was done meanwhile.
pub(crate) async fn resume_signed_out(core: Arc<Core>) {
    for project in core.project_ids() {
        let Ok(state) = core.project_state(&project) else {
            continue;
        };
        for chat in state.chats.keys() {
            // A project or an agent that is gone: nothing to start.
            let Ok(spec) = chat_spec(&core, chat) else {
                continue;
            };
            if let Err(e) = core.engine.resume_signed_out_chat(spec).await {
                tracing::warn!(%chat, error = %e, "cannot resume a chat that was signed out");
            }
        }
    }
}

#[derive(Deserialize)]
pub struct PermissionBody {
    decision: PermissionDecision,
    /// The paired phone it comes from.
    #[serde(default)]
    device: Option<DeviceRef>,
}

pub async fn answer(
    State(state): State<AppState>,
    Path((chat, request)): Path<(String, String)>,
    ApiJson(body): ApiJson<PermissionBody>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = ChatId::from(chat);
    find(core, &id)?;
    let request = RequestId::from(request);
    let done = core
        .engine
        .answer_chat_permission_from(&id, &request, body.decision, body.device);
    match done {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(refusal) => Err(answered::or_answered(core, &request, refusal.into()).await),
    }
}

/// Stops the chat session (the next message resumes it).
pub async fn stop(
    State(state): State<AppState>,
    Path(chat): Path<String>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = ChatId::from(chat);
    find(core, &id)?;
    core.engine.stop_chat(&id);
    Ok(StatusCode::NO_CONTENT)
}

/// How long a deletion waits for the agent of the chat to stop.
const END_LIMIT: Duration = Duration::from_secs(20);

/// Stops the chat, then deletes its conversation and its images. The tasks it created stay.
pub async fn delete(
    State(state): State<AppState>,
    Path(chat): Path<String>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let id = ChatId::from(chat);
    let (project, _) = find(core, &id)?;
    if project_conversation::chat_of(core, &project).as_ref() == Some(&id) {
        return Err(ApiError::invalid(
            "project_conversation",
            "the conversation of a project is forgotten from its own page",
        ));
    }
    // Out of the project first: a message written meanwhile does not start it again.
    core.append_project(&project, ProjectEvent::ChatDeleted { chat: id.clone() })?;
    if !core.engine.end_chat(&id, END_LIMIT).await {
        tracing::warn!(chat = %id, "a deleted chat takes long to stop");
    }
    lock(&core.chat_digests).remove(&id);
    let dir = core.layout.chat_dir(&project, &id);
    match std::fs::remove_dir_all(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!(chat = %id, error = %e, "the folder of a deleted chat stays");
        }
        _ => {}
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn attachment(
    State(state): State<AppState>,
    Path((chat, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let core = &state.core;
    let id = ChatId::from(chat);
    let (project, _) = find(core, &id)?;
    attachment_response(&core.layout.chat_attachments(&project, &id), &file)
}
