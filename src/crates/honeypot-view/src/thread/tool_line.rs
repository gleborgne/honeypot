//! One tool call of an agent as a line: what it did, how it went, and what it opens on (the
//! output of a command, the changes of an edit, the pictures it gave back).

use honeypot_client::DiffLine;
use honeypot_client::facts::{relative_to, tool_path};
use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;
use serde_json::Value;

use super::edit_diff::{counts, edit_lines};
use crate::viewmodel::{self, ImageRef, ToolUse};

/// Lines kept of an output or of an edit: the rest is in the raw log.
pub(super) const DETAIL_LINES: usize = 200;
/// Longest line kept, in characters.
const LONGEST: usize = 400;
/// A longer command shows whole in the detail.
const LONG_COMMAND: usize = 90;

/// The tools that draw a picture, in lower case: Antigravity, then Codex.
const DRAWING_TOOLS: [&str; 2] = ["generate_image", "image generation"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Read,
    Search,
    Write,
    Run,
    Web,
    /// Any other tool.
    Use,
}

impl Verb {
    /// "Reads", "Runs"… before what it acts on.
    pub fn text(self) -> String {
        tr(match self {
            Self::Read => "ui.talk.verb.read",
            Self::Search => "ui.talk.verb.search",
            Self::Write => "ui.talk.verb.write",
            Self::Run => "ui.talk.verb.run",
            Self::Web => "ui.talk.verb.web",
            Self::Use => "ui.talk.verb.use",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// No result came: it runs, or its turn was cut.
    Pending,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    Text {
        /// The whole command, when the line cannot show it.
        command: Option<String>,
        text: String,
    },
    Changes {
        path: String,
        lines: Vec<DiffLine>,
    },
}

/// A picture a tool gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    /// Its file in the folder of the conversation.
    Stored(ImageRef),
    /// Inside the result, in base64: the journals of older versions.
    Inline { media_type: String, data: String },
}

impl Picture {
    /// The bytes of a picture inside the result. `None`: to fetch, or not a picture after all.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        use base64::Engine as _;
        let Self::Inline { data, .. } = self else {
            return None;
        };
        base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .ok()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolLine {
    pub seq: u64,
    pub at: Timestamp,
    pub verb: Verb,
    pub what: String,
    /// The agent's own words for a command ("Runs the tests").
    pub purpose: Option<String>,
    pub outcome: Outcome,
    /// How long it took, when it is known.
    pub seconds: Option<u64>,
    /// Lines read.
    pub read: Option<usize>,
    /// The file it wrote, as the worktree names it.
    pub wrote: Option<String>,
    pub added: u32,
    pub removed: u32,
    pub detail: Option<Detail>,
    pub pictures: Vec<Picture>,
    /// It drew them: they are what was asked, not a view of the work.
    pub draws: bool,
}

impl ToolLine {
    /// The end of the line: "96 lines", "failed, 4 s", "4 s".
    pub fn note(&self) -> Option<String> {
        let took = self.seconds.filter(|s| *s > 0).map(viewmodel::format_span);
        match (self.outcome, took) {
            (Outcome::Pending, _) => None,
            (Outcome::Failed, Some(time)) => Some(trf("ui.talk.failed_in", &[("time", time)])),
            (Outcome::Failed, None) => Some(tr("ui.talk.failed")),
            (Outcome::Done, took) => match self.read {
                Some(n) => Some(trn("ui.talk.lines", n)),
                None => took,
            },
        }
    }

    pub(super) fn contains(&self, has: impl Fn(&str) -> bool) -> bool {
        has(&self.what)
            || match &self.detail {
                Some(Detail::Text { command, text }) => {
                    has(text) || command.as_deref().is_some_and(&has)
                }
                Some(Detail::Changes { lines, .. }) => lines.iter().any(|l| has(&l.text)),
                None => false,
            }
    }

    /// What it does now, in words: the agent's own when it gave some.
    pub fn doing(&self) -> String {
        self.purpose
            .clone()
            .unwrap_or_else(|| format!("{} {}", self.verb.text(), self.what))
    }
}

/// `None` for an entry which is not a tool call. `roots`: the folders the agent works in; its
/// files are named from there.
pub(super) fn tool_line(entry: &TranscriptEntry, roots: &[String]) -> Option<ToolLine> {
    let TranscriptItem::ToolCall {
        tool,
        input,
        output,
        is_error,
        ended_at,
        attachments,
        ..
    } = &entry.item
    else {
        return None;
    };
    let short = |path: &str| {
        roots
            .iter()
            .map(|root| relative_to(path, root))
            .min_by_key(String::len)
            .unwrap_or_else(|| path.to_owned())
    };
    let text_of = |key: &str| input.get(key).and_then(Value::as_str);
    let path = tool_path(input).map(short);
    let lower = tool.to_ascii_lowercase();
    let (verb, what) = match viewmodel::tool_use(tool, input) {
        ToolUse::Read(_) if matches!(lower.as_str(), "grep" | "glob") => (
            Verb::Search,
            text_of("pattern").unwrap_or_default().to_owned(),
        ),
        ToolUse::Read(what) => (Verb::Read, path.clone().unwrap_or(what)),
        ToolUse::Write(what) => (Verb::Write, path.clone().unwrap_or(what)),
        ToolUse::Command(what) => (Verb::Run, what),
        ToolUse::Web(what) => (Verb::Web, what),
        ToolUse::Other { tool, detail } if detail.is_empty() => (Verb::Use, tool),
        ToolUse::Other { tool, detail } => (Verb::Use, format!("{tool} {detail}")),
    };
    let outcome = match output {
        None => Outcome::Pending,
        Some(_) if *is_error => Outcome::Failed,
        Some(_) => Outcome::Done,
    };
    let text = output.as_ref().map(plain_text).unwrap_or_default();
    let changes = if verb == Verb::Write {
        changes_of(input)
    } else {
        Vec::new()
    };
    let (added, removed) = counts(&changes);
    let mut pictures = output.as_ref().map(pictures_of).unwrap_or_default();
    pictures.extend(ImageRef::all(attachments).into_iter().map(Picture::Stored));
    let read = (verb == Verb::Read && outcome == Outcome::Done && pictures.is_empty())
        .then(|| text.trim_end().lines().count())
        .filter(|n| *n > 0);
    let long = what.contains('\n') || what.chars().count() > LONG_COMMAND;
    let command = (long && verb == Verb::Run).then(|| what.clone());
    let detail = if !changes.is_empty() && outcome != Outcome::Failed {
        Some(Detail::Changes {
            path: path.clone().unwrap_or_default(),
            lines: changes.into_iter().take(DETAIL_LINES).collect(),
        })
    } else {
        // The end of a command says how it went; the start of a file says what it is.
        let text = cut(&text, verb == Verb::Run);
        (!text.is_empty() || command.is_some()).then_some(Detail::Text { command, text })
    };
    Some(ToolLine {
        seq: entry.seq,
        at: entry.ts,
        verb,
        what: first_line(&what),
        purpose: text_of("description")
            .filter(|t| verb == Verb::Run && !t.trim().is_empty())
            .map(str::to_owned),
        outcome,
        seconds: ended_at.map(|end| viewmodel::seconds_since(entry.ts, end)),
        read,
        wrote: path.filter(|_| verb == Verb::Write),
        added,
        removed,
        detail,
        pictures,
        draws: DRAWING_TOOLS.contains(&lower.as_str()),
    })
}

fn first_line(text: &str) -> String {
    text.trim()
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(LONGEST)
        .collect()
}

/// The changes a write call carries: the text it replaces, or the whole file it writes.
fn changes_of(input: &Value) -> Vec<DiffLine> {
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let edit = |value: &Value| edit_lines(&text(value, "old_string"), &text(value, "new_string"));
    match input.get("edits").and_then(Value::as_array) {
        Some(edits) => edits.iter().flat_map(edit).collect(),
        None if input.get("old_string").is_some() => edit(input),
        None => edit_lines("", &text(input, "content")),
    }
}

/// The text of a tool result: a string, or the text parts of a list of contents.
fn plain_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(plain_text)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => ["text", "content", "stdout", "output"]
            .iter()
            .find_map(|key| map.get(*key))
            .map(plain_text)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// The pictures of a tool result, in the shape of the Claude messages (`source.data`) and of MCP
/// (`data`, `mimeType`).
fn pictures_of(value: &Value) -> Vec<Picture> {
    match value {
        Value::Array(parts) => parts.iter().flat_map(pictures_of).collect(),
        Value::Object(map) if map.get("type").and_then(Value::as_str) == Some("image") => {
            let source = map.get("source").unwrap_or(value);
            let media_type = ["media_type", "mimeType"]
                .iter()
                .find_map(|key| source.get(*key))
                .and_then(Value::as_str);
            match (media_type, source.get("data").and_then(Value::as_str)) {
                (Some(media_type), Some(data)) => vec![Picture::Inline {
                    media_type: media_type.to_owned(),
                    data: data.to_owned(),
                }],
                _ => Vec::new(),
            }
        }
        Value::Object(map) => map.get("content").map(pictures_of).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The first or the last lines, and how many are missing.
fn cut(text: &str, keep_end: bool) -> String {
    let text = text.trim_end();
    if text.trim().is_empty() {
        return String::new();
    }
    let total = text.lines().count();
    let more = total.saturating_sub(DETAIL_LINES);
    let shown = text
        .lines()
        .skip(if keep_end { more } else { 0 })
        .take(DETAIL_LINES)
        .map(|l| l.chars().take(LONGEST).collect::<String>());
    let missing = (more > 0).then(|| trn("ui.thread.tools.more_lines", more));
    let (before, after) = if keep_end {
        (missing, None)
    } else {
        (None, missing)
    };
    before
        .into_iter()
        .chain(shown)
        .chain(after)
        .collect::<Vec<_>>()
        .join("\n")
}

/// "2 files read, 3 commands run".
pub fn tools_title(lines: &[ToolLine]) -> String {
    let kinds = [
        (Verb::Read, "ui.talk.tools.read"),
        (Verb::Search, "ui.talk.tools.search"),
        (Verb::Write, "ui.talk.tools.write"),
        (Verb::Run, "ui.talk.tools.run"),
        (Verb::Web, "ui.talk.tools.web"),
        (Verb::Use, "ui.talk.tools.use"),
    ];
    kinds
        .iter()
        .filter_map(|(verb, key)| {
            let n = lines.iter().filter(|l| l.verb == *verb).count();
            (n > 0).then(|| trn(key, n))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn failures(lines: &[ToolLine]) -> usize {
    lines
        .iter()
        .filter(|l| l.outcome == Outcome::Failed)
        .count()
}
