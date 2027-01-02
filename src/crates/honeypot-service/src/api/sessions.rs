//! Agent sessions read as a chat, and human messages to them (§6 "Mode chat").
//!
//! Shared by the agents of an execution and the free chats (`chats.rs`): the message body,
//! the attachment download, and the transcript answer.

use std::cell::LazyCell;
use std::collections::BTreeMap;
use std::path::Path as FsPath;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use honeypot_core::projection::{
    AccountsInUse, SessionSummary, TranscriptEntry, TranscriptItem, agent_context, agent_settings,
    reply_suggestion, sessions,
};
use honeypot_core::{
    AgentRef, ContextUse, EventEnvelope, ExecutionEvent, ExecutionId, HarnessKind, SessionControls,
    SessionSettings,
};
use honeypot_engine::messages::{self, Sending, SentMessage, SessionInfo};
use honeypot_engine::{AtRest, Typed, at_rest};
use honeypot_harness::{ImageInput, UserMessage};
use serde::{Deserialize, Serialize};

use super::afterword::write_to;
use super::receipts::{Before, once};
use super::{ApiJson, ApiQuery, execution_id};

mod window;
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
    /// Wait for the end of the running turn, even when the harness could read it at once.
    #[serde(default)]
    pub(super) hold: bool,
    /// Chosen by the client: the same one again does nothing and gets the same answer. Absent:
    /// every call is another message.
    #[serde(default)]
    pub(super) id: Option<String>,
}

impl From<MessageBody> for UserMessage {
    fn from(body: MessageBody) -> Self {
        UserMessage {
            text: body.text,
            images: body.images,
        }
    }
}

/// The model and the effort an agent that does not work goes on with.
#[derive(Serialize)]
struct NextSession {
    model: Option<String>,
    effort: Option<String>,
}

/// What an agent runs with: from its session, or from its profile when it does not work.
#[derive(Serialize)]
struct RunsWith {
    /// The rules of the agent already let it do everything without asking.
    full_access: bool,
    /// The running session, `null` when the agent is not running now.
    live: Option<SessionInfo>,
    /// `null` when `live` tells it.
    next: Option<NextSession>,
}

impl RunsWith {
    /// `rest`: read once for all the agents of the run, and only when one does not work.
    fn of(
        core: &Core,
        id: &ExecutionId,
        agent: &str,
        rest: &LazyCell<BTreeMap<String, AtRest>, impl FnOnce() -> BTreeMap<String, AtRest>>,
    ) -> Self {
        let live = core.engine.agent_session(id, agent);
        let rest = live.is_none().then(|| rest.get(agent).cloned()).flatten();
        Self {
            full_access: core.engine.has_full_access(id, agent)
                || rest.as_ref().is_some_and(|rest| rest.full_access),
            live,
            next: rest.map(|rest| NextSession {
                model: rest.model,
                effort: rest.effort,
            }),
        }
    }
}

/// What is known of a conversation, whether its session runs or not.
#[derive(Serialize)]
pub struct Conversation {
    /// What its harness lets the human do.
    controls: SessionControls,
    /// What the human chose for it.
    settings: SessionSettings,
    /// What its context held last.
    context: ContextUse,
    /// The account it works under (`claude/work`), or the one it would start under.
    quota: String,
    /// What the human may answer to its last turn, as its harness guesses it.
    #[serde(skip_serializing_if = "Option::is_none")]
    suggestion: Option<String>,
}

/// What its journal alone says of a conversation.
#[derive(Debug, Clone, Default)]
pub struct Recorded {
    settings: SessionSettings,
    context: ContextUse,
    accounts: AccountsInUse,
    suggestion: Option<String>,
}

impl Recorded {
    pub fn of(events: &[EventEnvelope<ExecutionEvent>], agent: &str) -> Self {
        Self::with_accounts(events, agent, AccountsInUse::of(events))
    }

    fn with_accounts(
        events: &[EventEnvelope<ExecutionEvent>],
        agent: &str,
        accounts: AccountsInUse,
    ) -> Self {
        Self {
            settings: agent_settings(events, agent),
            context: agent_context(events, agent),
            accounts,
            suggestion: reply_suggestion(events, agent),
        }
    }
}

impl Conversation {
    pub fn from_recorded(core: &Core, harness: HarnessKind, recorded: &Recorded) -> Self {
        Self {
            controls: core.engine.controls(harness),
            settings: recorded.settings.clone(),
            context: recorded.context,
            quota: match recorded.accounts.get(harness) {
                Some(used) => used.quota(),
                None => core.engine.account_for_new_work(harness).to_string(),
            },
            suggestion: recorded.suggestion.clone(),
        }
    }
}

#[derive(Serialize)]
pub struct SessionView {
    #[serde(flatten)]
    summary: SessionSummary,
    #[serde(flatten)]
    conversation: Conversation,
    #[serde(flatten)]
    runs_with: RunsWith,
}

#[derive(Serialize)]
struct TranscriptView<'a> {
    agent: String,
    #[serde(flatten)]
    conversation: Conversation,
    #[serde(flatten)]
    runs_with: RunsWith,
    entries: &'a [TranscriptEntry],
    /// The message it is writing, by finished paragraphs: it follows `entries`, also when those
    /// are `unchanged`.
    #[serde(skip_serializing_if = "Option::is_none")]
    typed: Option<TranscriptEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unchanged: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    has_older: bool,
}

/// What an agent is writing, as an entry after the others. `None` once its message is there.
pub(super) fn being_written(
    typed: Option<Typed>,
    entries: &[TranscriptEntry],
) -> Option<TranscriptEntry> {
    let typed = typed?;
    let said = |entry: &TranscriptEntry| {
        entry.seq > typed.after && matches!(entry.item, TranscriptItem::AgentMessage { .. })
    };
    let last = entries.iter().map(|entry| entry.seq).max().unwrap_or(0);
    (!entries.iter().any(said)).then(|| TranscriptEntry {
        seq: last.max(typed.after) + 1,
        ts: typed.at,
        item: TranscriptItem::AgentMessage { text: typed.text },
    })
}

type Events = Vec<EventEnvelope<ExecutionEvent>>;

#[derive(Clone)]
struct SavedTranscript {
    revision: uuid::Uuid,
    harness: HarnessKind,
    recorded: Recorded,
    entries: Vec<TranscriptEntry>,
}

#[derive(Deserialize)]
pub struct TranscriptQuery {
    known: Option<String>,
    limit: Option<usize>,
}

mod cache;
pub(crate) use cache::TranscriptCache;

/// Without the content of the tool calls: see [`TranscriptCache::outline`].
fn journal(core: &Core, id: &ExecutionId) -> ApiResult<Arc<Events>> {
    let exec = core
        .exec_ref(id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    core.transcript.outline(id, &exec.folder.run_events(id))
}

/// The agents of an execution that had a session, in start order.
pub async fn list(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<Vec<SessionView>>> {
    super::thread::journal_read(move || {
        let core = &state.core;
        let id = execution_id(execution);
        let events = journal(core, &id)?;
        let rest = LazyCell::new(|| at_rest(&events));
        let accounts = AccountsInUse::of(&events);
        Ok(Json(
            sessions(&events)
                .into_iter()
                .map(|summary| SessionView {
                    conversation: Conversation::from_recorded(
                        core,
                        summary.harness,
                        &Recorded::with_accounts(&events, &summary.agent, accounts.clone()),
                    ),
                    runs_with: RunsWith::of(core, &id, &summary.agent, &rest),
                    summary,
                })
                .collect(),
        ))
    })
    .await
}

/// One agent's session as a chat.
pub async fn get_transcript(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
    ApiQuery(query): ApiQuery<TranscriptQuery>,
) -> ApiResult<Response> {
    let requested = std::time::Instant::now();
    super::thread::conversation_read(move || {
        let started = std::time::Instant::now();
        let core = &state.core;
        let id = execution_id(execution);
        // Before the journal: a message that ends meanwhile is found there.
        let typed = core.engine.typed(&id, &agent);
        let (events, saved, has_older) = core.transcript.open(core, &id, &agent, query.limit)?;
        let loaded = std::time::Instant::now();
        let rest = LazyCell::new(|| at_rest(&events));
        let revision = query
            .limit
            .map(|limit| format!("{}-{limit}", saved.revision));
        let unchanged = revision.is_some() && query.known == revision;
        let view = TranscriptView {
            conversation: Conversation::from_recorded(core, saved.harness, &saved.recorded),
            runs_with: RunsWith::of(core, &id, &agent, &rest),
            typed: being_written(typed, &saved.entries),
            entries: if unchanged { &[] } else { &saved.entries },
            revision,
            unchanged,
            has_older,
            agent,
        };
        // Keep encoding on the bounded blocking pool, off the async runtime.
        let projected = std::time::Instant::now();
        let mut response = Json(view).into_response();
        let timing = format!(
            "queue;dur={:.3}, journal;dur={:.3}, controls;dur={:.3}, encode;dur={:.3}",
            (started - requested).as_secs_f64() * 1000.,
            (loaded - started).as_secs_f64() * 1000.,
            (projected - loaded).as_secs_f64() * 1000.,
            projected.elapsed().as_secs_f64() * 1000.
        );
        if let Ok(value) = HeaderValue::from_str(&timing) {
            response.headers_mut().insert("server-timing", value);
        }
        Ok(response)
    })
    .await
}

/// Writes to an agent; answered once the message is journaled (and its images stored). One
/// that has finished takes its conversation up again.
pub async fn send(
    State(state): State<AppState>,
    Path((execution, agent)): Path<(String, String)>,
    ApiJson(body): ApiJson<MessageBody>,
) -> ApiResult<(StatusCode, Json<SentMessage>)> {
    let core = Arc::clone(&state.core);
    let key = body.id.clone();
    let sent = once(&state.core, key, |key| async move {
        let to = AgentRef {
            execution: execution_id(execution),
            agent,
        };
        send_once(&core, to, body, key).await
    });
    Ok((StatusCode::CREATED, Json(sent.await?)))
}

async fn send_once(
    core: &Core,
    to: AgentRef,
    body: MessageBody,
    key: Option<String>,
) -> ApiResult<SentMessage> {
    let id = to.execution.clone();
    if core.exec_ref(&id).is_none() {
        return Err(ApiError::not_found(
            "unknown_execution",
            format!("no execution {id}"),
        ));
    }
    let sending = Sending {
        hold: body.hold,
        id: key,
    };
    let message: UserMessage = body.into();
    if let Some(key) = &sending.id
        && let Some(before) = Before::of_run(core, &id, key)?
    {
        before.check(Some(&to), &message)?;
        before.finish(core, &message, &sending).await?;
        return Ok(SentMessage {
            id: key.clone(),
            delivery: before.delivery,
            attachments: before.attachments,
        });
    }
    let sent = write_to(core, &id, &to.agent, message, sending).await?;
    super::documents::discussed(core, &to, &sent.id);
    Ok(sent)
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
    attachment_response(&exec.folder.run_attachments(&id), &file)
}

#[test]
fn the_last_transcript_is_shared_only_for_the_same_journal_revision() {
    let cache = TranscriptCache::default();
    let id = ExecutionId::from("run");
    let mut journal = Arc::new(vec![EventEnvelope {
        v: 1,
        seq: 1,
        ts: jiff::Timestamp::UNIX_EPOCH,
        event: ExecutionEvent::AgentSessionStarted {
            step: "build".into(),
            agent: "dev".into(),
            name: "dev".into(),
            harness: HarnessKind::Codex,
            model: None,
            account: None,
            handover: false,
        },
    }]);
    let first = cache.read(&id, "dev", &journal.clone()).unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &cache.read(&id, "dev", &journal).unwrap()
    ));
    assert!(cache.read(&id, "other", &journal).is_err());
    Arc::make_mut(&mut journal).push(EventEnvelope {
        v: 1,
        seq: 2,
        ts: jiff::Timestamp::UNIX_EPOCH,
        event: ExecutionEvent::AgentMessage {
            step: "build".into(),
            agent: "dev".into(),
            text: "done".into(),
        },
    });
    let updated = cache.read(&id, "dev", &journal.clone()).unwrap();
    assert_eq!(updated.entries.len(), first.entries.len() + 1);
    cache.forget(&id);
    assert!(!Arc::ptr_eq(
        &updated,
        &cache.read(&id, "dev", &journal).unwrap()
    ));
}
