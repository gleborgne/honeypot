//! Agent sessions, transcripts, messages and chats.

use super::*;
use honeypot_core::ChatId;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct ApiLive {
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub accepts_images: bool,
    #[serde(default)]
    pub queues_mid_turn: bool,
}

impl From<ApiLive> for LiveSession {
    fn from(live: ApiLive) -> Self {
        LiveSession {
            busy: live.busy,
            accepts_images: live.accepts_images,
            queues_mid_turn: live.queues_mid_turn,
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
    #[serde(default)]
    pub live: Option<ApiLive>,
}

pub fn agent_session(session: ApiSession) -> AgentSession {
    AgentSession {
        agent: session.agent,
        name: session.name,
        step: session.step,
        harness: session.harness,
        model: session.model,
        messages: session.messages,
        live: session.live.map(Into::into),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiTranscript {
    pub agent: String,
    #[serde(default)]
    pub live: Option<ApiLive>,
    #[serde(default)]
    pub entries: Vec<Value>,
}

/// Transcript entries; an entry of a kind this app does not know (a newer service) is skipped.
pub fn transcript_entries(raw: &[Value]) -> Vec<TranscriptEntry> {
    raw.iter()
        .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
        .collect()
}

pub fn agent_transcript(transcript: ApiTranscript) -> AgentTranscript {
    AgentTranscript {
        entries: transcript_entries(&transcript.entries),
        agent: transcript.agent,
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
    json!({ "text": message.text, "images": images })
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
    #[serde(default)]
    pub live: Option<ApiLive>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiChatDetail {
    #[serde(flatten)]
    pub chat: ApiChat,
    #[serde(default)]
    pub home: String,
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
    ChatSummary {
        id: chat.id.clone(),
        title: chat.title.clone().unwrap_or_default(),
        agent: harness_label(&chat.harness, chat.model.as_deref()),
        agent_def: chat.agent.clone().unwrap_or_else(|| "chat".to_owned()),
        minutes_ago: minutes_between(chat.last_activity, now),
    }
}

pub fn chat_detail(detail: ApiChatDetail, now: Timestamp) -> ChatDetail {
    let entries = transcript_entries(&detail.entries);
    ChatDetail {
        summary: chat_summary(&detail.chat, now),
        live: detail.chat.live.map(Into::into),
        // The engine does not track files: they come from the tool calls of the conversation.
        writing: crate::facts::chat_writing(&entries, detail.chat.live.is_some_and(|l| l.busy)),
        changed: crate::facts::chat_changed(&entries, &detail.home),
        home: detail.home,
        entries,
    }
}
