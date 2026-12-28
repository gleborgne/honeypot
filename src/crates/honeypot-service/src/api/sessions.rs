//! Agent sessions read as a chat, and human messages to them (§6 "Mode chat").
//!
//! Shared by the agents of an execution and the free chats (`chats.rs`): the message body,
//! the attachment download, and the transcript answer.

use crate::core::lock;
use std::cell::LazyCell;
use std::collections::BTreeMap;
use std::path::Path as FsPath;
use std::sync::{Arc, Mutex, Weak};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use honeypot_core::projection::{
    AccountsInUse, SessionSummary, TranscriptEntry, agent_context, agent_settings,
    reply_suggestion, sessions, transcript,
};
use honeypot_core::{
    AgentRef, ContextUse, EventEnvelope, ExecutionEvent, ExecutionId, HarnessKind, SessionControls,
    SessionSettings,
};
use honeypot_engine::messages::{self, SentMessage, SessionInfo};
use honeypot_engine::{AtRest, at_rest};
use honeypot_harness::{ImageInput, UserMessage};
use serde::{Deserialize, Serialize};

use super::afterword::write_to;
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
    /// Wait for the end of the running turn, even when the harness could read it at once.
    #[serde(default)]
    pub(super) hold: bool,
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
pub struct TranscriptView {
    agent: String,
    #[serde(flatten)]
    conversation: Conversation,
    #[serde(flatten)]
    runs_with: RunsWith,
    #[serde(serialize_with = "serialize_entries")]
    entries: Arc<SavedTranscript>,
}

type Events = Vec<EventEnvelope<ExecutionEvent>>;

struct SavedTranscript {
    execution: ExecutionId,
    agent: String,
    source: Weak<Events>,
    harness: HarnessKind,
    recorded: Recorded,
    entries: Vec<TranscriptEntry>,
}

fn serialize_entries<S: serde::Serializer>(
    saved: &SavedTranscript,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    saved.entries.serialize(serializer)
}

/// Keep just the last transcript. JournalTail appends through Arc::make_mut, so
/// a weak pointer identifies an exact revision without pinning its event array.
#[derive(Default)]
pub(crate) struct TranscriptCache(Mutex<Option<Arc<SavedTranscript>>>);

impl TranscriptCache {
    pub(crate) fn prune(&self) {
        let old = lock(&self.0).take_if(|saved| saved.source.strong_count() == 0);
        drop(old);
    }

    pub(crate) fn forget(&self, id: &ExecutionId) {
        lock(&self.0).take_if(|saved| saved.execution == *id);
    }

    fn read(
        &self,
        id: &ExecutionId,
        agent: &str,
        events: &Arc<Events>,
    ) -> ApiResult<Arc<SavedTranscript>> {
        let source = Arc::downgrade(events);
        if let Some(saved) = lock(&self.0).as_ref()
            && saved.execution == *id
            && saved.agent == agent
            && saved.source.ptr_eq(&source)
        {
            return Ok(Arc::clone(saved));
        }
        let summary = sessions(events)
            .into_iter()
            .find(|s| s.agent == agent)
            .ok_or_else(|| {
                ApiError::not_found(
                    "unknown_agent",
                    format!("no session of agent {agent} in execution {id}"),
                )
            })?;
        let saved = Arc::new(SavedTranscript {
            execution: id.clone(),
            agent: agent.into(),
            source,
            harness: summary.harness,
            recorded: Recorded::of(events, agent),
            entries: transcript(events, agent),
        });
        // Uncached large journals have no other owner to reuse this result.
        if Arc::strong_count(events) > 1 {
            let previous = lock(&self.0).replace(saved.clone());
            drop(previous);
        }
        Ok(saved)
    }
}

fn journal(core: &Core, id: &ExecutionId) -> ApiResult<Arc<Events>> {
    let exec = core
        .exec_ref(id)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {id}")))?;
    let path = exec.folder.run_events(id);
    Ok(core.run_events(&path)?)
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
) -> ApiResult<Json<TranscriptView>> {
    super::thread::journal_read(move || {
        let core = &state.core;
        let id = execution_id(execution);
        let events = journal(core, &id)?;
        let saved = core.transcript.read(&id, &agent, &events)?;
        let rest = LazyCell::new(|| at_rest(&events));
        Ok(Json(TranscriptView {
            conversation: Conversation::from_recorded(core, saved.harness, &saved.recorded),
            runs_with: RunsWith::of(core, &id, &agent, &rest),
            entries: saved,
            agent,
        }))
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
    let core = &state.core;
    let id = execution_id(execution);
    if core.exec_ref(&id).is_none() {
        return Err(ApiError::not_found(
            "unknown_execution",
            format!("no execution {id}"),
        ));
    }
    let hold = body.hold;
    let sent = write_to(core, &id, &agent, body.into(), hold).await?;
    let to = AgentRef {
        execution: id,
        agent,
    };
    super::documents::discussed(core, &to, &sent.id);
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
