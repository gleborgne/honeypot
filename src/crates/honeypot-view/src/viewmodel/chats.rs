//! Conversations with an agent (§6 "Mode chat", §9): bubbles, tools, new chats and the
//! task they suggest.

use honeypot_client::*;
use honeypot_i18n::trf;

use crate::accounts;
use crate::points::human_words;
use crate::thread::BackgroundLine;

use super::{PermissionFacts, TagKind, ToolUse, permission_facts, tool_use};

/// An image of a conversation: its file in the conversation's `attachments/` folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageRef {
    pub file: String,
    pub media_type: String,
}

impl ImageRef {
    pub fn all(attachments: &[honeypot_core::Attachment]) -> Vec<Self> {
        attachments
            .iter()
            .map(|a| Self {
                file: a.file.clone(),
                media_type: a.media_type.clone(),
            })
            .collect()
    }
}

/// One bubble of a conversation with an agent, folded from its transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatMessage {
    User {
        text: String,
        /// Images sent with it, to fetch and show as thumbnails.
        images: Vec<ImageRef>,
        /// Written during a turn of a harness that cannot read it then: waits for the turn end.
        waiting: bool,
        /// Its id in the conversation.
        message: String,
    },
    /// What the agent said and did during (part of) a turn.
    Agent {
        text: Vec<String>,
        tools: Vec<ToolUse>,
        /// What it drew, and what its tools gave back.
        images: Vec<ImageRef>,
    },
    /// The agent asked to run a tool; `decision` is `None` while nobody answered.
    Permission {
        request: honeypot_core::RequestId,
        tool: ToolUse,
        /// What the request is about (category, exact target, hints).
        facts: Box<PermissionFacts>,
        decision: Option<bool>,
        /// When it was answered.
        answered_at: Option<jiff::Timestamp>,
    },
    /// A command it left running while it did something else.
    Background(BackgroundLine),
    /// What happened to its account.
    Note(String),
    Error(String),
}

pub fn tool_use_text(tool: &ToolUse) -> String {
    let line = |key: &str, what: &String| trf(key, &[("what", what.clone())]).to_string();
    match tool {
        ToolUse::Read(what) => line("ui.chats.tool.read", what),
        ToolUse::Write(what) => line("ui.chats.tool.write", what),
        ToolUse::Command(what) => line("ui.chats.tool.command", what),
        ToolUse::Web(what) => line("ui.chats.tool.web", what),
        ToolUse::Other { tool, detail } if detail.is_empty() => tool.clone(),
        ToolUse::Other { tool, detail } => format!("{tool} · {detail}"),
    }
}

/// The chip of a tool call under an agent message: `lu · notes/plan.md`, `commande · ls`.
pub fn tool_chip_text(tool: &ToolUse) -> String {
    let line = |key: &str, what: &String| trf(key, &[("what", what.clone())]).to_string();
    match tool {
        ToolUse::Read(what) => line("ui.chats.chip.read", what),
        ToolUse::Write(what) => line("ui.chats.chip.write", what),
        ToolUse::Command(what) => line("ui.chats.chip.command", what),
        ToolUse::Web(what) => line("ui.chats.chip.web", what),
        other => tool_use_text(other),
    }
}

/// Folds a transcript into bubbles: the messages and tool calls of the agent between two human
/// messages (or turn ends) share one bubble; permissions and errors stand alone.
pub fn chat_messages(entries: &[TranscriptEntry]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::new();
    // The last bubble still takes what the agent says.
    let mut open = false;
    let mut accounts = accounts::Changes::default();
    for entry in entries {
        match &entry.item {
            TranscriptItem::AgentMessage { text } => {
                if text.trim().is_empty() {
                    continue;
                }
                let (texts, ..) = agent_bubble(&mut out, &mut open);
                texts.push(text.trim().to_owned());
            }
            TranscriptItem::AgentImages { attachments } => {
                let (.., images) = agent_bubble(&mut out, &mut open);
                images.extend(ImageRef::all(attachments));
            }
            TranscriptItem::ToolCall {
                tool,
                input,
                attachments,
                ..
            } => {
                let (_, tools, images) = agent_bubble(&mut out, &mut open);
                tools.push(tool_use(tool, input));
                images.extend(ImageRef::all(attachments));
            }
            TranscriptItem::Permission {
                request,
                tool,
                input,
                decision,
                answered_at,
            } => {
                open = false;
                out.push(ChatMessage::Permission {
                    request: request.clone(),
                    tool: tool_use(tool, input),
                    facts: Box::new(permission_facts(tool, input, None)),
                    decision: decision.map(|d| d != honeypot_core::PermissionDecision::Deny),
                    answered_at: *answered_at,
                });
            }
            TranscriptItem::HumanMessage {
                id,
                text,
                attachments,
                delivered,
                ..
            } => {
                open = false;
                out.push(ChatMessage::User {
                    text: human_words(text),
                    images: ImageRef::all(attachments),
                    waiting: !delivered,
                    message: id.clone(),
                });
            }
            TranscriptItem::TurnCompleted
            | TranscriptItem::TurnStopped
            | TranscriptItem::Compacted { .. }
            | TranscriptItem::SignedOut
            | TranscriptItem::SettingsChanged { .. } => open = false,
            TranscriptItem::SessionStarted { .. } => {
                open = false;
                out.extend(accounts.note(entry).map(ChatMessage::Note));
            }
            TranscriptItem::OutOfCredit { harness, account } => {
                open = false;
                let name = accounts::worked_under(*harness, account.as_ref());
                out.push(ChatMessage::Note(trf(
                    "ui.talk.note.out_of_credit",
                    &[("name", name)],
                )));
            }
            TranscriptItem::BackgroundCommand { command, ended_at } => {
                open = false;
                out.push(ChatMessage::Background(BackgroundLine::new(
                    command, entry.ts, *ended_at,
                )));
            }
            TranscriptItem::Error { message } => {
                open = false;
                out.push(ChatMessage::Error(message.clone()));
            }
        }
    }
    out
}

/// The agent of the root folder that runs free chats by default (§9).
pub const CHAT_AGENT: &str = "chat";

/// Harnesses offered when opening a chat when the service lists none (V1 harnesses).
const DEFAULT_HARNESSES: [&str; 2] = ["claude", "codex"];

/// The harnesses to choose from: those the scheduler knows (`GET /harnesses`; a quota is
/// `codex/work`, the harness is the part before the slash), else the V1 ones. Not `acp`: its
/// command is in the file of an agent.
pub fn chat_harnesses(usage: &[HarnessUsage]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for u in usage {
        let harness = u.name.split('/').next().unwrap_or_default();
        if !matches!(harness, "" | "acp") && !out.iter().any(|h| h == harness) {
            out.push(harness.to_owned());
        }
    }
    if out.is_empty() {
        out = DEFAULT_HARNESSES.map(str::to_owned).to_vec();
    }
    out
}

/// What to ask the service when opening a chat. The agent (default `chat`) brings its harness
/// and model; the human can override both. Without a `chat` agent and without an agent chosen,
/// the first harness is taken (the service would refuse with `harness_required`).
pub fn new_chat(
    agent: Option<&str>,
    harness: Option<&str>,
    model: &str,
    has_chat_agent: bool,
    harnesses: &[String],
) -> NewChat {
    let harness = harness.map(str::to_owned).or_else(|| {
        (agent.is_none() && !has_chat_agent)
            .then(|| harnesses.first().cloned())
            .flatten()
    });
    let model = model.trim();
    NewChat {
        agent: agent.map(str::to_owned),
        harness,
        model: (!model.is_empty()).then(|| model.to_owned()),
    }
}

/// State of a chat session: the i18n key of its label and the tag colour. A chat that never
/// ran is "ready", not "stopped".
pub fn chat_state(live: Option<&LiveSession>, started: bool) -> (&'static str, TagKind) {
    match live {
        None if !started => ("ui.chats.state_ready", TagKind::Info),
        None => ("ui.chats.state_stopped", TagKind::Info),
        Some(live) if live.busy => ("ui.chats.state_running", TagKind::Run),
        Some(_) => ("ui.chats.state_idle", TagKind::Wait),
    }
}

/// The task a chat suggests (§9 "Créer une tâche"): the human reads, corrects and saves it in
/// the new-task screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskDraft {
    pub title: String,
    pub description: String,
}

/// Longest title of a task drafted from a chat, in characters.
const DRAFT_TITLE_CHARS: usize = 80;

/// Drafts a task from a conversation: the first line of the first human message names it; the
/// human messages make its description, followed by the agent's last answer quoted (that is
/// where it usually sums the work up).
pub fn task_draft(entries: &[TranscriptEntry]) -> TaskDraft {
    let humans: Vec<&str> = entries
        .iter()
        .filter_map(|e| match &e.item {
            TranscriptItem::HumanMessage { text, .. } if !text.trim().is_empty() => {
                Some(text.trim())
            }
            _ => None,
        })
        .collect();
    let title = humans
        .first()
        .and_then(|text| text.lines().map(str::trim).find(|l| !l.is_empty()))
        .map(|line| {
            let mut title: String = line.chars().take(DRAFT_TITLE_CHARS).collect();
            if line.chars().count() > DRAFT_TITLE_CHARS {
                title.push('…');
            }
            title
        })
        .unwrap_or_default();
    let mut description = humans.join("\n\n");
    let last_answer = entries.iter().rev().find_map(|e| match &e.item {
        TranscriptItem::AgentMessage { text } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    if let Some(answer) = last_answer {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        let quoted: Vec<String> = answer.lines().map(|l| format!("> {l}")).collect();
        description.push_str(&quoted.join("\n"));
    }
    TaskDraft { title, description }
}

fn agent_bubble<'a>(
    out: &'a mut Vec<ChatMessage>,
    open: &mut bool,
) -> (
    &'a mut Vec<String>,
    &'a mut Vec<ToolUse>,
    &'a mut Vec<ImageRef>,
) {
    if !*open || !matches!(out.last(), Some(ChatMessage::Agent { .. })) {
        out.push(ChatMessage::Agent {
            text: Vec::new(),
            tools: Vec::new(),
            images: Vec::new(),
        });
    }
    *open = true;
    match out.last_mut() {
        Some(ChatMessage::Agent {
            text,
            tools,
            images,
        }) => (text, tools, images),
        _ => unreachable!("an agent bubble was just pushed"),
    }
}

#[cfg(test)]
mod tests;
