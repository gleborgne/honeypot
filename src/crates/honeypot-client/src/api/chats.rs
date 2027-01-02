//! Agent sessions, transcripts, messages and chats.

use super::*;
use honeypot_core::{ChatId, RequestId};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Deserialize)]
pub struct ApiLive {
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub accepts_images: bool,
    #[serde(default)]
    pub queues_mid_turn: bool,
    #[serde(default)]
    pub signed_out: bool,
    #[serde(default)]
    pub out_of_credit: bool,
    /// Model and effort of the next turn.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl From<ApiLive> for LiveSession {
    fn from(live: ApiLive) -> Self {
        LiveSession {
            busy: live.busy,
            accepts_images: live.accepts_images,
            queues_mid_turn: live.queues_mid_turn,
            signed_out: live.signed_out,
            out_of_credit: live.out_of_credit,
        }
    }
}

/// What the service tells of every conversation, next to `live`. An older service tells nothing:
/// the harness then supports nothing.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApiConversation {
    #[serde(default)]
    pub controls: SessionControls,
    #[serde(default)]
    pub settings: SessionSettings,
    /// Only told for the agents of an execution.
    #[serde(default)]
    pub full_access: bool,
    #[serde(default)]
    pub context: ContextUse,
    #[serde(default)]
    pub quota: Option<String>,
    /// What an agent that does not work goes on with. An older service does not tell it.
    #[serde(default)]
    pub next: Option<ApiNext>,
    #[serde(default)]
    pub suggestion: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApiNext {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl ApiConversation {
    /// `model`: the one of the agent, for a session that does not run.
    fn state(self, live: Option<&ApiLive>, model: Option<&str>) -> ConversationState {
        let (model, effort) = match (live, self.next) {
            (Some(live), _) => (live.model.clone(), live.effort.clone()),
            (None, Some(next)) => (next.model, next.effort),
            (None, None) => (
                self.settings.model.clone().or(model.map(str::to_owned)),
                self.settings.effort.clone(),
            ),
        };
        ConversationState {
            controls: self.controls,
            settings: self.settings,
            full_access: self.full_access,
            model,
            effort,
            context: self.context,
            quota: self.quota,
            suggestion: self.suggestion,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiSession {
    pub agent: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub messages: usize,
    #[serde(flatten)]
    pub conversation: ApiConversation,
    #[serde(default)]
    pub live: Option<ApiLive>,
}

pub fn agent_session(session: ApiSession) -> AgentSession {
    AgentSession {
        agent: session.agent,
        name: session.name,
        step: session.step,
        harness: session.harness,
        messages: session.messages,
        conversation: session
            .conversation
            .state(session.live.as_ref(), session.model.as_deref()),
        model: session.model,
        live: session.live.map(Into::into),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiTranscript {
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub unchanged: bool,
    #[serde(default)]
    pub has_older: bool,
    pub agent: String,
    #[serde(flatten)]
    pub conversation: ApiConversation,
    #[serde(default)]
    pub live: Option<ApiLive>,
    #[serde(default)]
    pub entries: Vec<Value>,
    /// The message it is writing, after the others.
    #[serde(default)]
    pub typed: Option<Value>,
}

/// Transcript entries; an entry of a kind this app does not know (a newer service) is skipped.
pub fn transcript_entries(raw: &[Value]) -> Vec<TranscriptEntry> {
    raw.iter()
        .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
        .collect()
}

pub fn agent_transcript(transcript: ApiTranscript) -> AgentTranscript {
    AgentTranscript {
        has_older: transcript.has_older,
        entries: transcript
            .entries
            .into_iter()
            .chain(transcript.typed)
            .filter_map(|entry| serde_json::from_value(entry).ok())
            .collect(),
        agent: transcript.agent,
        conversation: transcript
            .conversation
            .state(transcript.live.as_ref(), None),
        live: transcript.live.map(Into::into),
    }
}

/// Body of `POST .../messages`: the text and the images in base64.
pub fn message_body(message: &OutgoingMessage) -> Value {
    use base64::Engine as _;
    let images: Vec<Value> = message
        .images
        .iter()
        .map(|image| {
            json!({
                "media_type": image.media_type,
                "data": base64::engine::general_purpose::STANDARD.encode(&image.bytes),
            })
        })
        .collect();
    let mut body = json!({ "text": message.text, "images": images });
    if message.hold {
        body["hold"] = json!(true);
    }
    if let Some(id) = &message.id {
        body["id"] = json!(id);
    }
    body
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiSent {
    pub delivery: MessageDelivery,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiChat {
    pub id: ChatId,
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    /// Agent definition (`chat` by default).
    #[serde(default)]
    pub agent: Option<String>,
    pub last_activity: Timestamp,
    #[serde(flatten)]
    pub conversation: ApiConversation,
    #[serde(default)]
    pub live: Option<ApiLive>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiChatDetail {
    #[serde(flatten)]
    pub chat: ApiChat,
    #[serde(default)]
    pub home: String,
    /// An older service does not tell it: nothing can be answered then.
    #[serde(default)]
    pub waiting_requests: Vec<RequestId>,
    #[serde(default)]
    pub entries: Vec<Value>,
}

/// Body of `POST /projects/{p}/chats`: only what the human chose (the rest comes from the
/// `chat` agent).
pub fn new_chat_body(options: &NewChat) -> Value {
    let mut body = serde_json::Map::new();
    let mut put = |key: &str, value: &Option<String>| {
        if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            body.insert(key.to_owned(), json!(value));
        }
    };
    put("agent", &options.agent);
    put("harness", &options.harness);
    put("model", &options.model);
    Value::Object(body)
}

/// `claude · sonnet`.
pub fn harness_label(harness: &str, model: Option<&str>) -> String {
    match model {
        Some(model) if !model.is_empty() => format!("{harness} · {model}"),
        _ => harness.to_owned(),
    }
}

/// A chat of the list. An untitled chat has an empty title: the screen names it.
pub fn chat_summary(chat: &ApiChat, now: Timestamp) -> ChatSummary {
    // The one it runs now: the human may have changed it since the creation.
    let model = (chat.live.as_ref().and_then(|live| live.model.as_deref()))
        .or(chat.conversation.settings.model.as_deref())
        .or(chat.model.as_deref());
    ChatSummary {
        id: chat.id.clone(),
        title: chat.title.clone().unwrap_or_default(),
        agent: harness_label(&chat.harness, model),
        agent_def: chat.agent.clone().unwrap_or_else(|| "chat".to_owned()),
        minutes_ago: minutes_between(chat.last_activity, now),
    }
}

pub fn chat_detail(detail: ApiChatDetail, now: Timestamp) -> ChatDetail {
    let entries = transcript_entries(&detail.entries);
    let summary = chat_summary(&detail.chat, now);
    let ApiChat {
        conversation,
        live,
        model,
        ..
    } = detail.chat;
    let conversation = conversation.state(live.as_ref(), model.as_deref());
    let live: Option<LiveSession> = live.map(Into::into);
    ChatDetail {
        summary,
        conversation,
        live,
        waiting: detail.waiting_requests,
        // The engine does not track files: they come from the tool calls of the conversation.
        writing: crate::facts::chat_writing(&entries, live.is_some_and(|l| l.busy)),
        changed: crate::facts::chat_changed(&entries, &detail.home),
        home: detail.home,
        entries,
    }
}

#[cfg(test)]
mod tests;
