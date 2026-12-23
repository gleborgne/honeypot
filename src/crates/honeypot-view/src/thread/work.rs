//! The work of one agent as blocks, its tool calls folded.

use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_core::{Actor, PermissionDecision, RequestId};
use honeypot_i18n::{trf, trn};
use jiff::Timestamp;

use super::stamp;
use crate::viewmodel::{self, ToolUse};

#[derive(Debug, Clone, PartialEq)]
pub struct ToolLine {
    pub tool: ToolUse,
    /// The first lines of what it gave back.
    pub output: Option<String>,
    pub failed: bool,
}

/// One block of the work of an agent, oldest first. `seq` is its place in the journal.
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// What another agent asked of it.
    Order {
        seq: u64,
        text: String,
        stamp: String,
        first: bool,
    },
    Human {
        seq: u64,
        text: String,
        images: Vec<viewmodel::ImageRef>,
        stamp: String,
        waiting: bool,
        concierge: bool,
    },
    Said {
        seq: u64,
        text: String,
        stamp: String,
    },
    /// Tool calls in a row, folded in one line.
    Tools {
        seq: u64,
        title: String,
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
}

/// The transcript of an agent, its tool calls folded.
pub fn work(entries: &[TranscriptEntry], now: Timestamp) -> Vec<Work> {
    let mut out: Vec<Work> = Vec::new();
    for entry in entries {
        let seq = entry.seq;
        let stamp = || stamp(entry.ts, now);
        match &entry.item {
            TranscriptItem::AgentMessage { text } if text.trim().is_empty() => {}
            TranscriptItem::AgentMessage { text } => out.push(Work::Said {
                seq,
                text: text.trim().to_owned(),
                stamp: stamp(),
            }),
            TranscriptItem::ToolCall {
                tool,
                input,
                output,
                is_error,
                ..
            } => {
                let line = ToolLine {
                    tool: viewmodel::tool_use(tool, input),
                    output: output.as_ref().and_then(output_text),
                    failed: *is_error,
                };
                match out.last_mut() {
                    Some(Work::Tools { lines, .. }) => lines.push(line),
                    _ => out.push(Work::Tools {
                        seq,
                        title: String::new(),
                        lines: vec![line],
                    }),
                }
            }
            TranscriptItem::HumanMessage {
                text,
                attachments,
                delivered,
                from,
                ..
            } => out.push(match from {
                Actor::Agent(_) => Work::Order {
                    seq,
                    text: text.trim().to_owned(),
                    stamp: stamp(),
                    first: !out.iter().any(|w| matches!(w, Work::Order { .. })),
                },
                from => Work::Human {
                    seq,
                    text: text.trim().to_owned(),
                    images: attachments
                        .iter()
                        .map(|a| viewmodel::ImageRef {
                            file: a.file.clone(),
                            media_type: a.media_type.clone(),
                        })
                        .collect(),
                    stamp: stamp(),
                    waiting: !delivered,
                    concierge: *from == Actor::Concierge,
                },
            }),
            TranscriptItem::Permission {
                request,
                tool,
                input,
                decision,
                ..
            } => out.push(Work::Permission {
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
            }),
            TranscriptItem::Error { message } => out.push(Work::Error {
                seq,
                text: message.clone(),
            }),
            TranscriptItem::TurnCompleted
            | TranscriptItem::TurnStopped
            | TranscriptItem::Compacted { .. }
            | TranscriptItem::SignedOut
            | TranscriptItem::SettingsChanged { .. }
            | TranscriptItem::SessionStarted { .. } => {}
        }
    }
    for block in &mut out {
        if let Work::Tools { title, lines, .. } = block {
            *title = tools_title(lines);
        }
    }
    out
}

/// A catalog key and the calls it counts.
type ToolKind = (&'static str, fn(&ToolUse) -> bool);

/// "Edits loader.ts" for one call, "Reads 3 files, runs 2 commands" for several.
fn tools_title(lines: &[ToolLine]) -> String {
    if let [only] = lines {
        return viewmodel::tool_use_text(&only.tool);
    }
    let kinds: [ToolKind; 5] = [
        ("ui.thread.tools.read", |t| matches!(t, ToolUse::Read(_))),
        ("ui.thread.tools.write", |t| matches!(t, ToolUse::Write(_))),
        ("ui.thread.tools.command", |t| {
            matches!(t, ToolUse::Command(_))
        }),
        ("ui.thread.tools.web", |t| matches!(t, ToolUse::Web(_))),
        ("ui.thread.tools.other", |t| {
            matches!(t, ToolUse::Other { .. })
        }),
    ];
    let text = kinds
        .iter()
        .filter_map(|(key, is)| {
            let n = lines.iter().filter(|l| is(&l.tool)).count();
            (n > 0).then(|| trn(key, n).to_string())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Lines of an output worth showing: the rest is in the raw log.
pub(super) const OUTPUT_LINES: usize = 12;

/// The text of a tool result: a string, or the text parts of a list of contents.
pub(super) fn output_text(output: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    fn text(value: &Value) -> String {
        match value {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts.iter().map(text).collect::<Vec<_>>().join("\n"),
            Value::Object(map) => ["text", "content", "stdout", "output"]
                .iter()
                .find_map(|key| map.get(*key))
                .map(text)
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
    let all = text(output);
    let all = all.trim_end();
    if all.trim().is_empty() {
        return None;
    }
    let mut kept: Vec<String> = all
        .lines()
        .take(OUTPUT_LINES)
        .map(|l| l.chars().take(200).collect())
        .collect();
    let more = all.lines().count().saturating_sub(OUTPUT_LINES);
    if more > 0 {
        kept.push(trn("ui.thread.tools.more_lines", more));
    }
    Some(kept.join("\n"))
}
