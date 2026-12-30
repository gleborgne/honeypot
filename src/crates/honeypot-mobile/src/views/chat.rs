//! The free chats: the list, one of them, and what the human writes, allows and stops there.

use std::collections::HashSet;

use honeypot_client::{
    ChatActivity, ChatDetail, ClientError, ConversationRef, ProjectSummary, TranscriptEntry,
    TranscriptItem,
};
use honeypot_core::{ChatId, ProjectId, RequestId};
use honeypot_i18n::{tr, trf};
use honeypot_view::own_commands::{kept_settings, same_chat};
use honeypot_view::thread::stamp;
use honeypot_view::viewmodel::{
    CHAT_AGENT, ChatMessage, ImageRef, chat_harnesses, chat_messages, format_age, new_chat,
    tool_chip_text,
};
use jiff::Timestamp;

use super::accept;
use super::conversation::session_view;
use super::permission::Asked;
use super::request::{taken, unknown_or_answered};
use super::thread::message;
use crate::caller::{Pc, is_name};
use crate::dto::{
    AnswerBody, AnswerKind, ChatRow, ChatView, CloseBody, Created, ImageLink, MessageBody,
    NewChatBody, ThreadBlock, ThreadView, UnreadView,
};
use crate::images;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// The latest chats a phone is given, all projects together.
const CHATS: usize = 100;

pub(crate) fn list(pc: &Pc<'_>) -> Answer<Vec<ChatRow>> {
    let mut rows: Vec<(u32, ChatRow)> = Vec::new();
    for project in pc.projects()? {
        // One project whose folder is gone must not hide the chats of the others.
        let chats = match pc.chat_activity(&project.id) {
            Ok(chats) => chats,
            Err(error @ (ClientError::Unavailable(_) | ClientError::Unauthorized)) => {
                return Err(error.into());
            }
            Err(error) => {
                tracing::warn!(%error, project = %project.id, "the chats of a project are left out");
                continue;
            }
        };
        let name = project.label();
        rows.extend(
            chats
                .iter()
                .map(|chat| (chat.summary.minutes_ago, row(chat, &name))),
        );
    }
    let mut seen = HashSet::new();
    rows.retain(|(_, row)| seen.insert(row.id.clone()));
    rows.sort_by_key(|(minutes, _)| *minutes);
    rows.truncate(CHATS);
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

fn row(chat: &ChatActivity, project: &str) -> ChatRow {
    ChatRow {
        id: chat.summary.id.to_string(),
        title: chat.summary.title.clone(),
        project: project.to_owned(),
        agent: chat.summary.agent.clone(),
        when: format_age(chat.summary.minutes_ago),
        busy: chat.busy,
        waiting: chat.waiting,
    }
}

#[derive(serde::Deserialize, Default)]
pub(crate) struct Window {
    cursor: Option<String>,
    #[serde(default)]
    older: bool,
}

#[derive(serde::Serialize)]
pub(crate) struct Page {
    #[serde(flatten)]
    view: ChatView,
    cursor: String,
    /// Insert the previously received blocks here. Missing means replace everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    reuse: Option<usize>,
}

fn fingerprint(blocks: &[ThreadBlock]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, blocks).expect("serializable thread");
    format!("{:x}", hash.finalize())
}

impl Window {
    fn range(&self, blocks: &[ThreadBlock]) -> Option<std::ops::Range<usize>> {
        let mut parts = self.cursor.as_ref()?.split(':');
        let start = parts.next()?.parse().ok()?;
        let end = parts.next()?.parse().ok()?;
        let previous = blocks.get(start..end)?;
        // A long outage must not turn a refresh into an unbounded download.
        if blocks.len() - end > 100 {
            return None;
        }
        (parts.next()? == fingerprint(previous)).then_some(start..end)
    }

    fn page(&self, blocks: &mut Vec<ThreadBlock>) -> (String, Option<usize>, bool) {
        let known = self.range(blocks);
        let end = blocks.len();
        let start = match &known {
            Some(range) if self.older => range.start.saturating_sub(100),
            Some(range) => range.start,
            None => end.saturating_sub(100),
        };
        let cursor = format!("{start}:{end}:{}", fingerprint(&blocks[start..]));
        let reuse = known.map(|range| {
            let at = range.start - start;
            blocks.drain(range);
            at
        });
        blocks.drain(..start);
        (cursor, reuse, start > 0)
    }
}

pub(crate) fn view(pc: &Pc<'_>, id: &ChatId, window: Window) -> Answer<Page> {
    let chat = pc.chat(id)?;
    let project = project_of(pc, id)?.map_or_else(String::new, |project| project.label());
    let mut blocks = blocks(id, &chat, pc.now);
    let busy = chat.live.is_some_and(|live| live.busy);
    let activity = ChatActivity {
        summary: chat.summary.clone(),
        busy,
        waiting: (blocks.iter()).any(|block| matches!(block, ThreadBlock::Ask { .. })),
    };
    let (cursor, reuse, cut) = window.page(&mut blocks);
    Ok(Page {
        cursor,
        reuse,
        view: ChatView {
            row: row(&activity, &project),
            session: session_view(&chat.conversation, busy),
            credit: super::credit::of_chat(pc, &chat),
            thread: ThreadView {
                blocks,
                cut,
                can_write: true,
                // Its next message starts the session, which says no if it cannot read them.
                accepts_images: chat.live.is_none_or(|live| live.accepts_images),
                busy,
            },
        },
    })
}

/// The project that holds the chat.
fn project_of(pc: &Pc<'_>, id: &ChatId) -> Answer<Option<ProjectSummary>> {
    let holds = |project: &ProjectId| {
        let chats = pc.chats(project).unwrap_or_default();
        chats.iter().any(|chat| &chat.id == id)
    };
    let mut projects = pc.projects()?.into_iter();
    Ok(projects.find(|project| holds(&project.id)))
}

/// The conversation as blocks. The bubbles do not carry their time: it is read in the entries
/// that open them, in the same order.
fn blocks(id: &ChatId, chat: &ChatDetail, now: Timestamp) -> Vec<ThreadBlock> {
    let author = chat.summary.agent.clone();
    let mut opened = Openings::new(&chat.entries);
    let mut out = Vec::new();
    for (ix, message) in chat_messages(&chat.entries).into_iter().enumerate() {
        let block = |part: &str| format!("{ix}{part}");
        match message {
            ChatMessage::User {
                text,
                images,
                waiting,
                message,
            } => out.push(ThreadBlock::Mine {
                id: block(""),
                stamp: opened.next(Opening::Human, now),
                unread: waiting.then(|| UnreadView {
                    message,
                    agent: None,
                    text: text.clone(),
                    can_send_now: chat.conversation.controls.stop_turn,
                }),
                text,
                images: links(id, &images),
                waiting,
            }),
            ChatMessage::Agent {
                text,
                tools,
                images,
            } => {
                let at = opened.next(Opening::Agent, now);
                if !tools.is_empty() {
                    let done: Vec<String> = tools.iter().map(tool_chip_text).collect();
                    out.push(ThreadBlock::Event {
                        id: block("t"),
                        text: without_folders(&done.join(" · ")),
                        alert: false,
                    });
                }
                if !text.is_empty() || !images.is_empty() {
                    out.push(ThreadBlock::Theirs {
                        id: block(""),
                        agent: None,
                        author: author.clone(),
                        stamp: at,
                        text: text.join("\n\n"),
                        images: links(id, &images),
                    });
                }
            }
            ChatMessage::Permission {
                request,
                decision,
                answered_at,
                ..
            } => out.push(permission(
                &chat.entries,
                block(""),
                &request,
                decision,
                answered_at,
                chat.waiting.contains(&request),
                now,
            )),
            ChatMessage::Background(line) => out.push(ThreadBlock::Event {
                id: block(""),
                text: without_folders(&line.title()),
                alert: false,
            }),
            ChatMessage::Note(text) => out.push(ThreadBlock::Event {
                id: block(""),
                text: without_folders(&text),
                alert: false,
            }),
            ChatMessage::Error(text) => out.push(ThreadBlock::Event {
                id: block(""),
                text: without_folders(&text),
                alert: true,
            }),
        }
    }
    if let Some(writing) = chat.writing.clone().filter(|text| !text.trim().is_empty()) {
        out.push(ThreadBlock::Theirs {
            id: "writing".into(),
            agent: None,
            author,
            stamp: stamp(now, now),
            text: writing,
            images: Vec::new(),
        });
    }
    out
}

fn links(chat: &ChatId, images: &[ImageRef]) -> Vec<ImageLink> {
    let files = images.iter().map(|image| &image.file);
    files
        .filter(|file| is_name(file))
        .map(|file| images::link("chat", chat.as_str(), file))
        .collect()
}

fn permission(
    entries: &[TranscriptEntry],
    id: String,
    request: &RequestId,
    decision: Option<bool>,
    answered_at: Option<Timestamp>,
    waiting: bool,
    now: Timestamp,
) -> ThreadBlock {
    let asked = asked(entries, request);
    let command = asked.as_ref().map(|asked| asked.command.clone());
    let question = tr("mobile_gateway.chat.asks");
    match decision {
        None if waiting => ThreadBlock::Ask {
            id,
            request: request.to_string(),
            text: question,
            command,
            choices: asked.map_or_else(Vec::new, |asked| asked.choices()),
        },
        // Its turn was stopped, or its session is gone: nobody waits for the answer any more.
        None => ThreadBlock::Event {
            id,
            text: tr("mobile_gateway.chat.no_longer_asks"),
            alert: false,
        },
        Some(allowed) => ThreadBlock::Answered {
            id,
            question: command.unwrap_or(question),
            answer: answer_words(allowed),
            by: tr("ui.thread.you"),
            stamp: answered_at.map_or_else(String::new, |at| stamp(at, now)),
        },
    }
}

/// "Allowed", "Refused".
pub(super) fn answer_words(allowed: bool) -> String {
    tr(if allowed {
        "mobile_gateway.answered.allowed"
    } else {
        "mobile_gateway.answered.denied"
    })
}

/// The request as the harness made it.
fn asked(entries: &[TranscriptEntry], wanted: &RequestId) -> Option<Asked> {
    entries.iter().rev().find_map(|entry| match &entry.item {
        TranscriptItem::Permission {
            request,
            tool,
            input,
            ..
        } if request == wanted => Some(Asked::new(tool, input, "", None)),
        _ => None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Opening {
    Human,
    Agent,
}

/// When each bubble was opened, by whom.
struct Openings(std::vec::IntoIter<(Opening, Timestamp)>);

impl Openings {
    fn new(entries: &[TranscriptEntry]) -> Self {
        let mut out: Vec<(Opening, Timestamp)> = Vec::new();
        let mut open = false;
        for entry in entries {
            match &entry.item {
                TranscriptItem::HumanMessage { .. } => {
                    out.push((Opening::Human, entry.ts));
                    open = false;
                }
                TranscriptItem::AgentMessage { text } if text.trim().is_empty() => {}
                TranscriptItem::AgentMessage { .. }
                | TranscriptItem::AgentImages { .. }
                | TranscriptItem::ToolCall { .. } => {
                    if !open {
                        out.push((Opening::Agent, entry.ts));
                    }
                    open = true;
                }
                _ => open = false,
            }
        }
        Self(out.into_iter())
    }

    /// The time of the next bubble of that kind; empty when the two readings no longer agree.
    fn next(&mut self, wanted: Opening, now: Timestamp) -> String {
        match self.0.next() {
            Some((kind, at)) if kind == wanted => stamp(at, now),
            _ => String::new(),
        }
    }
}

pub(crate) fn write(pc: &Pc<'_>, id: &ChatId, body: MessageBody) -> Answer<()> {
    pc.send_chat(id, message(body)?)?;
    Ok(())
}

pub(crate) fn create(pc: &Pc<'_>, body: NewChatBody) -> Answer<Created> {
    // Before the chat exists: a refused picture must not leave an empty chat.
    let message = message(body.message)?;
    let project = pc
        .projects()?
        .into_iter()
        .find(|p| p.id.as_str() == body.project);
    let project = project.ok_or_else(Refusal::not_found)?.id;
    let has_chat_agent = (pc.agents(Some(&project))?.iter()).any(|agent| agent.name == CHAT_AGENT);
    let harnesses = chat_harnesses(&pc.counters()?.harnesses);
    let options = new_chat(None, None, "", has_chat_agent, &harnesses);
    let chat = pc.create_chat(&project, options)?;
    let sent = pc.send_chat(&chat, message).map_err(Refusal::from);
    let warning = match sent {
        Err(refusal) if refusal.breaks_the_call() => return Err(refusal),
        Err(refusal) => {
            let why = without_folders(&refusal.text());
            Some(trf("mobile_gateway.chat.not_sent", &[("why", why)]))
        }
        Ok(_) => None,
    };
    Ok(Created {
        id: chat.to_string(),
        warning,
    })
}

pub(crate) fn answer(
    pc: &Pc<'_>,
    id: &ChatId,
    request: &RequestId,
    body: AnswerBody,
) -> Answer<()> {
    let chat = pc.chat(id)?;
    let waiting = chat.waiting.contains(request);
    let asked = asked(&chat.entries, request).filter(|_| waiting);
    let asked = asked.ok_or_else(|| unknown_or_answered(pc, request))?;
    accept(&asked.choices(), &body)?;
    let allow = body.kind == AnswerKind::Allow;
    pc.answer_chat_from(&pc.device, id, request, allow)
        .map_err(|error| taken(pc, request, error))
}

/// Another chat that runs as this one does, with nothing said in it.
pub(crate) fn afresh(pc: &Pc<'_>, id: &ChatId) -> Answer<Created> {
    let chat = pc.chat(id)?;
    let said = |id: &ChatId| Created {
        id: id.to_string(),
        warning: None,
    };
    // A change of its settings says nothing.
    if chat_messages(&chat.entries).is_empty() && chat.live.is_none() {
        return Ok(said(id));
    }
    let project = project_of(pc, id)?.ok_or_else(Refusal::not_found)?;
    let new = pc.create_chat(&project.id, same_chat(&chat.summary))?;
    let mut created = said(&new);
    if let Some(settings) = kept_settings(&chat.conversation.settings)
        && let Err(error) = pc.change_settings(&ConversationRef::Chat(new), &settings)
    {
        let refusal = Refusal::from(error);
        if refusal.breaks_the_call() {
            return Err(refusal);
        }
        created.warning = Some(without_folders(&refusal.text()));
    }
    Ok(created)
}

pub(crate) fn delete(pc: &Pc<'_>, id: &ChatId, body: &CloseBody) -> Answer<()> {
    if !body.confirmed {
        return Err(Refusal::conflict("confirmation_required"));
    }
    Ok(pc.delete_chat(id)?)
}

/// Stops the running turn. A harness that cannot do it loses its session: the next message opens
/// it again.
pub(crate) fn stop(pc: &Pc<'_>, id: &ChatId) -> Answer<()> {
    match pc.stop_turn(&ConversationRef::Chat(id.clone())) {
        Err(ClientError::Api { code, .. }) if code == "no_turn" => Ok(()),
        Err(ClientError::Api { code, .. }) if code == "not_supported" => Ok(pc.stop_chat(id)?),
        other => Ok(other?),
    }
}

#[cfg(test)]
mod paging {
    use super::*;

    #[test]
    fn only_missing_blocks_are_transferred_and_edits_reset_the_window() {
        let history = |n: usize| {
            (0..n)
                .map(|i| ThreadBlock::Event {
                    id: i.to_string(),
                    text: format!("message {i}"),
                    alert: false,
                })
                .collect::<Vec<_>>()
        };
        let mut initial = history(500);
        let (cursor, _, cut) = Window::default().page(&mut initial);
        assert!(cut);
        assert_eq!(initial.len(), 100);
        let mut window = Window {
            cursor: Some(cursor),
            older: false,
        };
        let mut next = history(501);
        assert_eq!(window.page(&mut next).1, Some(0));
        assert_eq!(next.len(), 1);
        window.older = true;
        let mut older = history(501);
        assert_eq!(window.page(&mut older).1, Some(100));
        assert_eq!(older.len(), 101);
        let mut changed = history(501);
        changed.swap(450, 451);
        assert_eq!(window.page(&mut changed).1, None);
        assert_eq!(changed.len(), 100);
    }
}
