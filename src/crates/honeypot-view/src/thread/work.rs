//! The work of one agent as blocks, its tool calls in a row together.

use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_core::{Actor, PermissionDecision, RequestId};
use honeypot_i18n::trf;
use jiff::Timestamp;

use super::background::BackgroundLine;
use super::session::Note;
use super::talk::Hit;
use super::tool_line::{ToolLine, tool_line};
use crate::points::human_words;
use crate::{accounts, viewmodel};

/// One block of the work of an agent, oldest first. `seq` is its place in the journal.
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// What another agent asked of it.
    Order {
        seq: u64,
        at: Timestamp,
        text: String,
        /// The agent which asks.
        from: Option<honeypot_core::AgentRef>,
        first: bool,
    },
    Human {
        seq: u64,
        at: Timestamp,
        id: String,
        text: String,
        images: Vec<viewmodel::ImageRef>,
        concierge: bool,
    },
    Said {
        seq: u64,
        at: Timestamp,
        text: String,
    },
    /// Pictures the agent made for the human.
    Drawn {
        seq: u64,
        at: Timestamp,
        images: Vec<viewmodel::ImageRef>,
        /// Shown before, among the steps which fold.
        again: bool,
    },
    Tools {
        seq: u64,
        lines: Vec<ToolLine>,
    },
    Permission {
        seq: u64,
        request: RequestId,
        text: String,
        /// `None`: still waits.
        allowed: Option<bool>,
    },
    Error {
        seq: u64,
        text: String,
    },
    /// Left running while the agent does something else.
    Background {
        seq: u64,
        line: BackgroundLine,
    },
    /// What happened to the session, or what the human did with it.
    Note {
        seq: u64,
        at: Timestamp,
        note: Note,
    },
}

impl Work {
    pub fn seq(&self) -> u64 {
        match self {
            Self::Order { seq, .. }
            | Self::Human { seq, .. }
            | Self::Said { seq, .. }
            | Self::Drawn { seq, .. }
            | Self::Tools { seq, .. }
            | Self::Permission { seq, .. }
            | Self::Error { seq, .. }
            | Self::Background { seq, .. }
            | Self::Note { seq, .. } => *seq,
        }
    }

    /// Someone asks something: a new turn starts.
    pub fn is_ask(&self) -> bool {
        matches!(self, Self::Order { .. } | Self::Human { .. })
    }

    pub fn tools(&self) -> &[ToolLine] {
        match self {
            Self::Tools { lines, .. } => lines,
            _ => &[],
        }
    }

    /// Where the block holds these words, in lower case: once for a text, once per tool call.
    pub(super) fn hits(&self, needle: &str) -> Vec<Hit> {
        let has = |text: &str| text.to_lowercase().contains(needle);
        let block = self.seq();
        match self {
            Self::Order { text, .. }
            | Self::Human { text, .. }
            | Self::Said { text, .. }
            | Self::Error { text, .. } => has(text)
                .then_some(Hit { block, line: None })
                .into_iter()
                .collect(),
            Self::Tools { lines, .. } => lines
                .iter()
                .filter(|l| l.contains(has))
                .map(|l| Hit {
                    block,
                    line: Some(l.seq),
                })
                .collect(),
            Self::Background { line, .. } => has(&line.what)
                .then_some(Hit { block, line: None })
                .into_iter()
                .collect(),
            // Its card or its answer shows, not its words.
            Self::Drawn { .. } | Self::Permission { .. } | Self::Note { .. } => Vec::new(),
        }
    }
}

/// The block of one entry. `None`: nothing to show.
pub(super) fn block(entry: &TranscriptEntry, roots: &[String]) -> Option<Work> {
    let (seq, at) = (entry.seq, entry.ts);
    let note = |note| Work::Note { seq, at, note };
    Some(match &entry.item {
        TranscriptItem::AgentMessage { text } if text.trim().is_empty() => return None,
        TranscriptItem::AgentMessage { text } => Work::Said {
            seq,
            at,
            text: text.trim().to_owned(),
        },
        TranscriptItem::AgentImages { attachments } => Work::Drawn {
            seq,
            at,
            images: viewmodel::ImageRef::all(attachments),
            again: false,
        },
        TranscriptItem::ToolCall { .. } => Work::Tools {
            seq,
            lines: vec![tool_line(entry, roots)?],
        },
        TranscriptItem::HumanMessage {
            id,
            text,
            attachments,
            from,
            ..
        } => match from {
            Actor::Agent(from) => Work::Order {
                seq,
                at,
                text: text.trim().to_owned(),
                from: Some(from.clone()),
                first: false,
            },
            from => Work::Human {
                seq,
                at,
                id: id.clone(),
                text: human_words(text),
                images: viewmodel::ImageRef::all(attachments),
                concierge: *from == Actor::Concierge,
            },
        },
        TranscriptItem::Permission {
            request,
            tool,
            input,
            decision,
            ..
        } => Work::Permission {
            seq,
            request: request.clone(),
            text: trf(
                "ui.chats.permission",
                &[(
                    "tool",
                    viewmodel::tool_use_text(&viewmodel::tool_use(tool, input)),
                )],
            ),
            allowed: decision.map(|d| d != PermissionDecision::Deny),
        },
        TranscriptItem::Error { message } => Work::Error {
            seq,
            text: message.clone(),
        },
        TranscriptItem::BackgroundCommand { command, ended_at } => Work::Background {
            seq,
            line: BackgroundLine::new(command, at, *ended_at),
        },
        TranscriptItem::TurnStopped => note(Note::Stopped),
        TranscriptItem::SignedOut => note(Note::SignedOut),
        TranscriptItem::OutOfCredit { harness, account } => note(Note::OutOfCredit(
            accounts::worked_under(*harness, account.as_ref()),
        )),
        TranscriptItem::Compacted {
            tokens_before,
            tokens_after,
        } => note(Note::Compacted(tokens_before.zip(*tokens_after))),
        // Said by what they change: `talk` knows the settings and the account before.
        TranscriptItem::SettingsChanged { .. }
        | TranscriptItem::TurnCompleted
        | TranscriptItem::SessionStarted { .. } => return None,
    })
}
