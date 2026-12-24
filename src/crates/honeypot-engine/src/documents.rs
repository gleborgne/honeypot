//! Documents of the task, as agents use them: published once, read in part, with items
//! handled one by one.
//!
//! A document belongs to the task, not to a run: a [`DocumentHost`] (the service) stores the
//! versions, keeps the statuses and enforces the rules. This module holds what the agents see:
//! the index and the rules in their prompt, the reminder at the end of their turn, the excerpts
//! they read, and the Markdown artifacts published by themselves.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use honeypot_core::{
    AgentRef, DocumentKind, DocumentRecord, ItemCounts, ItemRecord, ItemSpec, ItemStatus, TaskId,
};
use serde::{Deserialize, Serialize};

use crate::execution::ctx::{ExecutionCtx, Scope};
use crate::tools::{AgentId, ToolError};

/// Longest text `read_document` returns at once.
const MAX_READ_CHARS: usize = 30_000;
/// Longest document accepted.
pub const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_NAME: usize = 64;
const MAX_SUMMARY_CHARS: usize = 300;

/// The agent acting on the documents of its task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentCaller {
    pub task: TaskId,
    pub agent: AgentRef,
}

/// A version to publish.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewDocument {
    pub name: String,
    pub kind: DocumentKind,
    pub title: String,
    pub summary: String,
    pub text: String,
    pub items: Vec<ItemSpec>,
    /// The version the author read before writing this one. Needed to replace a text of the
    /// human.
    pub based_on: Option<u32>,
    /// It is an artifact of the run: two runs may write the same name for different things.
    pub artifact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    pub name: String,
    pub version: u32,
}

/// One item of one document: `audit#F1`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemKey {
    pub document: String,
    pub item: String,
}

impl fmt::Display for ItemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.document, self.item)
    }
}

impl FromStr for ItemKey {
    type Err = ToolError;

    fn from_str(text: &str) -> Result<Self, ToolError> {
        let (document, item) = text
            .split_once('#')
            .filter(|(_, item)| !item.trim().is_empty())
            .ok_or_else(|| {
                ToolError::invalid(format!(
                    "{text:?} is not an item: write `<document>#<item>`, like `audit#F1`"
                ))
            })?;
        Ok(Self {
            document: document_name(document)?,
            item: item.trim().to_owned(),
        })
    }
}

/// A line of the index of the task's documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentBrief {
    pub name: String,
    pub kind: DocumentKind,
    pub title: String,
    pub summary: String,
    pub version: u32,
    pub items: ItemCounts,
}

/// What `read_document` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentExcerpt {
    pub name: String,
    pub title: String,
    pub version: u32,
    /// The whole text, or the part asked for.
    pub text: String,
    /// Headings of the document, when the text was too long to return whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<String>,
    /// Every item, or the one asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemBrief>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemBrief {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    pub status: ItemStatus,
    /// The agent in charge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// What was said about it, oldest first. Only when it is the item asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl ItemBrief {
    fn new(item: &ItemRecord, with_notes: bool) -> Self {
        let notes = item.log.iter().filter(|_| with_notes).filter_map(|entry| {
            let who = entry.by.agent().map_or("human", |a| a.agent.as_str());
            match (entry.status, &entry.text) {
                (Some(status), Some(text)) => Some(format!("{who}: {}: {text}", status.as_str())),
                (None, Some(text)) => Some(format!("{who}: {text}")),
                (_, None) => None,
            }
        });
        Self {
            id: item.id.clone(),
            title: item.title.clone(),
            severity: item.severity.clone(),
            status: item.status,
            agent: item.agent.as_ref().map(|a| a.agent.clone()),
            notes: notes.collect(),
        }
    }
}

/// Stores the documents of the tasks and enforces who may do what. Implemented by the service,
/// injected with [`crate::Engine::set_document_host`].
pub trait DocumentHost: Send + Sync {
    fn list(&self, task: &TaskId) -> Vec<DocumentBrief>;

    /// The last version: what the journal says about it, and its text.
    fn read(&self, task: &TaskId, name: &str) -> Result<(DocumentRecord, String), ToolError>;

    fn publish(&self, by: &DocumentCaller, new: NewDocument) -> Result<Published, ToolError>;

    fn update_item(
        &self,
        by: &DocumentCaller,
        item: &ItemKey,
        status: ItemStatus,
        note: Option<String>,
    ) -> Result<(), ToolError>;

    /// Whether `by` may give these items to an agent. Returns their titles.
    fn assignable(&self, by: &DocumentCaller, items: &[ItemKey]) -> Result<Vec<String>, ToolError>;

    /// Puts `to` in charge of the items, which are now being handled.
    fn assign(
        &self,
        by: &DocumentCaller,
        to: &AgentRef,
        items: &[ItemKey],
    ) -> Result<(), ToolError>;

    /// The items this agent is in charge of and did not finish, with their titles.
    fn unfinished(&self, agent: &DocumentCaller) -> Vec<(ItemKey, String)>;
}

/// The name a document is stored under: lowercase ASCII letters, digits, `-` and `_`.
pub fn document_name(raw: &str) -> Result<String, ToolError> {
    let raw = raw.trim();
    let raw = raw.strip_suffix(".md").unwrap_or(raw);
    let mut name = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(MAX_NAME);
    let name = name.trim_end_matches('-');
    // Devices on Windows, whatever the extension.
    let device = matches!(name, "con" | "prn" | "aux" | "nul")
        || (name.len() == 4
            && (name.starts_with("com") || name.starts_with("lpt"))
            && name.ends_with(|c: char| c.is_ascii_digit()));
    if name.is_empty() || device {
        return Err(ToolError::invalid(format!(
            "{raw:?} cannot be a name: use letters, digits and `-`, like `cache-audit`"
        )));
    }
    Ok(name.to_owned())
}

// ---------------------------------------------------------------------------
// Reading Markdown
// ---------------------------------------------------------------------------

/// Headings outside code blocks: (byte offset, level, title).
fn headings(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let (mut offset, mut fenced) = (0, false);
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced {
            let level = line.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) {
                let title = line[level..].trim().trim_end_matches('#').trim_end();
                out.push((offset, level, title));
            }
        }
        offset += line.len();
    }
    out
}

/// The section whose title matches, with its sub-sections.
fn section(text: &str, matches: impl Fn(&str) -> bool) -> Option<&str> {
    let all = headings(text);
    let ix = all.iter().position(|(_, _, title)| matches(title))?;
    let (start, level, _) = all[ix];
    let end = all[ix + 1..]
        .iter()
        .find(|(_, l, _)| *l <= level)
        .map_or(text.len(), |(offset, _, _)| *offset);
    Some(text[start..end].trim_end())
}

/// The section about an item: its id is a word of the heading (`### F1 — Slow query`).
pub fn item_section<'a>(text: &'a str, item: &str) -> Option<&'a str> {
    section(text, |title| {
        title
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .map(|word| word.trim_matches('.'))
            .any(|word| word.eq_ignore_ascii_case(item))
    })
}

fn named_section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let name = name.trim().trim_start_matches('#').trim();
    section(text, |title| title.eq_ignore_ascii_case(name)).or_else(|| {
        let name = name.to_lowercase();
        section(text, |title| title.to_lowercase().contains(&name))
    })
}

fn head(text: &str, chars: usize) -> &str {
    text.char_indices()
        .nth(chars)
        .map_or(text, |(end, _)| &text[..end])
}

/// The part of a document an agent asked for.
pub fn excerpt(
    name: String,
    record: &DocumentRecord,
    text: &str,
    part: Option<&str>,
    item: Option<&str>,
) -> Result<DocumentExcerpt, ToolError> {
    let titles = || -> Vec<String> {
        headings(text)
            .into_iter()
            .map(|(_, level, title)| format!("{} {title}", "#".repeat(level)))
            .collect()
    };
    let mut out = DocumentExcerpt {
        name,
        title: record.title.clone(),
        version: record.version,
        text: String::new(),
        headings: Vec::new(),
        items: Vec::new(),
    };
    let body = if let Some(id) = item {
        let found = record
            .items
            .iter()
            .find(|i| i.id.eq_ignore_ascii_case(id.trim()))
            .ok_or_else(|| {
                let ids: Vec<&str> = record.items.iter().map(|i| i.id.as_str()).collect();
                ToolError::not_found(format!("item {id:?}; its items: {}", ids.join(", ")))
            })?;
        out.items.push(ItemBrief::new(found, true));
        item_section(text, &found.id).unwrap_or_default()
    } else if let Some(part) = part {
        named_section(text, part).ok_or_else(|| {
            ToolError::not_found(format!(
                "section {part:?}; its headings:\n{}",
                titles().join("\n")
            ))
        })?
    } else {
        out.items = record
            .items
            .iter()
            .map(|i| ItemBrief::new(i, false))
            .collect();
        text
    };
    let kept = head(body, MAX_READ_CHARS);
    out.text = kept.to_owned();
    if kept.len() < body.len() {
        out.headings = titles();
        out.text.push_str(
            "\n\n[Cut here: too long. Read the rest with `section`, using a heading of the list.]",
        );
    }
    Ok(out)
}

/// Title, summary and kind of a Markdown artifact nobody described.
fn describe(name: &str, text: &str) -> (String, String, DocumentKind) {
    let title = headings(text)
        .first()
        .map(|(_, _, title)| (*title).to_owned())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| name.trim_end_matches(".md").to_owned());
    let paragraph: Vec<&str> = text
        .lines()
        .map(str::trim)
        .skip_while(|l| l.is_empty() || l.starts_with(['#', '-', '*', '|', '>', '`', '<']))
        .take_while(|l| !l.is_empty())
        .collect();
    let paragraph = paragraph.join(" ");
    let mut summary = head(&paragraph, MAX_SUMMARY_CHARS).to_owned();
    if summary.len() < paragraph.len() {
        summary.push('…');
    }
    let lower = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let kind = if has(&["plan"]) {
        DocumentKind::Plan
    } else if has(&["audit", "review", "findings"]) {
        DocumentKind::Audit
    } else if has(&["report", "summary", "result"]) {
        DocumentKind::Report
    } else {
        DocumentKind::Other
    };
    (title, summary, kind)
}

// ---------------------------------------------------------------------------
// The agents
// ---------------------------------------------------------------------------

/// What every agent is told about sharing its work, whatever its harness.
const RULES: &str = "\
## Sharing your work

The human and the other agents do not read your messages: what matters goes in the documents of \
the task.

- Publish every audit, plan or report with `publish_document`: write it to a file, then give its \
`path` and a summary of one or two sentences. When it lists points to handle, declare them as \
`items` (`F1`, `F2`…) and start the heading of each one with its id.
- Items you handle: `update_item` to `doing` when you start one, then to `done` (with a short \
proof) or `dropped` (with the reason) before you start the next one. Never all of them at the \
end: the human follows the work there.
- The points the human adds to the task are the items of the document `task-points`, also when \
they ask for them in a message. Read it, then follow each point the same way \
(`update_item` with `task-points#<number>`): do not copy them in a plan of yours.
- `write_note` for facts useful to the other agents. For the few things the person would want to \
know before the end, add the audience `human` with a kind: `milestone`, `warning` or `finding`. \
It is never required.
";

/// For an agent whose harness may not give a to-do list.
const REPORTED_PROGRESS: &str = "\
- The human follows your steps. For work in several steps, call `report_progress` as soon as you \
know them, with `current` 1, the titles of all the `steps`, and a `name` of two to four words that \
says what you work on, in the language of the task. When the human asked for several points, each \
point is a step.
- Call it again each time you start another step, with its number, and when the plan changes or \
the human adds a point, with the new `steps`. If you keep a to-do list, only the first call is \
needed.
- The human already sees the tools you use and the files you change: do not report them.
";

/// For an agent whose harness gives its to-do list: `report_progress` only gives it a name.
const SHOWN_PROGRESS: &str = "\
- The human already sees the tools you use, the files you change and your to-do list: do not \
report them. For work in several steps, keep that list up to date.
- Say who you are, once, as soon as you know what the work is: call `report_progress` with \
`current` 1 and a `name` of two to four words that says what you work on, in the language of the \
task. The human sees this name instead of your id. Do not call it again.
";

impl ExecutionCtx {
    pub(crate) fn document_caller(&self, agent: &AgentId) -> DocumentCaller {
        DocumentCaller {
            task: self.task.id.clone(),
            agent: AgentRef {
                execution: self.id.clone(),
                agent: agent.to_string(),
            },
        }
    }

    /// The rules and the index of what is already there. Empty without a host: the tools do
    /// not work either.
    pub(crate) fn documents_prompt(&self, shows_its_plan: bool) -> String {
        let Some(host) = self.services.document_host() else {
            return String::new();
        };
        let mut out = String::new();
        let documents = host.list(&self.task.id);
        if !documents.is_empty() {
            out.push_str(
                "## Documents of the task\n\nRead them with `read_document`: one section or one \
                 item is often enough.\n\n",
            );
            for d in &documents {
                out.push_str(&format!("- `{}`: {}", d.name, d.title));
                if !d.summary.is_empty() {
                    out.push_str(&format!(". {}", d.summary));
                }
                if d.items.total > 0 {
                    out.push_str(&format!(
                        " ({} of {} items handled)",
                        d.items.handled(),
                        d.items.total
                    ));
                }
                out.push('\n');
            }
            out.push('\n');
        }
        let topics = crate::notes::topics(&self.folder.notes());
        if !topics.is_empty() {
            let names: Vec<String> = topics.iter().map(|t| format!("`{}`", t.topic)).collect();
            out.push_str(&format!(
                "Notes left by the agents (`read_notes`): {}\n\n",
                names.join(", ")
            ));
        }
        out.push_str(RULES);
        out.push_str(if shows_its_plan {
            SHOWN_PROGRESS
        } else {
            REPORTED_PROGRESS
        });
        out.push('\n');
        out
    }

    /// Publishes a Markdown artifact as a document of the task. `None`: it is not one, or
    /// there is nothing to publish to.
    pub(crate) fn publish_artifact(
        &self,
        agent: &AgentId,
        scope: &Scope,
        name: &str,
        content: &[u8],
    ) -> Option<Result<Published, ToolError>> {
        let host = self.services.document_host()?;
        if !name.ends_with(".md") {
            return None;
        }
        let text = std::str::from_utf8(content).ok()?;
        let (title, summary, kind) = describe(name, text);
        let new = NewDocument {
            name: scope.artifacts.journal_name(name),
            kind,
            title,
            summary,
            text: text.to_owned(),
            artifact: true,
            ..NewDocument::default()
        };
        let result = host.publish(&self.document_caller(agent), new);
        if let Err(e) = &result {
            tracing::debug!(artifact = name, error = %e, "the artifact is not published");
        }
        Some(result)
    }

    /// Asks an agent at work where it is. `None` without a host: the human follows nothing.
    pub(crate) fn news_prompt(
        &self,
        agent: &AgentId,
        actions: u32,
        minutes: u64,
    ) -> Option<String> {
        let open = self
            .services
            .document_host()?
            .unfinished(&self.document_caller(agent));
        let shown = if open.is_empty() {
            "No item is shown as being handled by you. If you work on an item of a document, set \
             it to `doing` with `update_item`. Otherwise say which step you are at with \
             `report_progress`."
                .to_owned()
        } else {
            let items: Vec<String> = open
                .iter()
                .map(|(key, title)| format!("- `{key}` ({title})"))
                .collect();
            format!(
                "The human sees you on:\n\n{}\n\nSet what is finished to `done` with a short proof \
                 (`update_item`), and what you work on now to `doing`. If this is still right, \
                 say which step of it you are at with `report_progress`.",
                items.join("\n")
            )
        };
        Some(format!(
            "HoneyPot (automatic message): {actions} actions and {minutes} min without news of \
             your progress. The human follows it on the screen.\n\n{shown}\n\nDo it now, then go on \
             with your work. Do not answer this message."
        ))
    }

    /// What an agent whose turn is over seems to have forgotten.
    pub(crate) fn reminder(
        &self,
        agent: &AgentId,
        missing: &[String],
        loose_ends: Vec<String>,
        step_open: bool,
    ) -> Option<String> {
        let mut points = Vec::new();
        for name in missing {
            points.push(format!(
                "you did not write the expected artifact `{name}` (`write_artifact`)"
            ));
        }
        if let Some(host) = self.services.document_host() {
            for (key, title) in host.unfinished(&self.document_caller(agent)) {
                points.push(format!(
                    "the item `{key}` ({title}) is still `doing`: set it to `done` with a short \
                     proof, to `dropped` with the reason, or back to `todo` with what remains \
                     (`update_item`)"
                ));
            }
        }
        points.extend(loose_ends);
        if step_open {
            points.push(
                "you did not call `complete_step`: call it if the work of the step is finished, \
                 otherwise go on"
                    .to_owned(),
            );
        }
        if points.is_empty() {
            return None;
        }
        Some(format!(
            "Before you finish (HoneyPot reminds you once):\n\n- {}\n\nDo what is missing, \
             without repeating your report.",
            points.join("\n- ")
        ))
    }
}

/// The instructions about the items an agent is created for.
pub(crate) fn assignment_prompt(items: &[ItemKey], titles: &[String]) -> String {
    let mut out = String::from(
        "\n\n## Your items\n\nYou are in charge of these items. Read each one with \
         `read_document` (`name` and `item`), then report on it with `update_item`:\n\n",
    );
    for (key, title) in items.iter().zip(titles) {
        out.push_str(&format!("- `{key}`: {title}\n"));
    }
    out
}

/// Reads the file an agent wants to publish: only from its own folders.
pub(crate) fn read_own_file(
    ctx: &ExecutionCtx,
    agent: &AgentId,
    workdir: &Path,
    path: &str,
) -> Result<String, ToolError> {
    let path = workdir.join(path);
    let cannot =
        |e: &dyn fmt::Display| ToolError::invalid(format!("cannot read {}: {e}", path.display()));
    let real = path.canonicalize().map_err(|e| cannot(&e))?;
    let (write, read) = ctx.dirs_of(agent).unwrap_or_default();
    let session = ctx.folder.run_sessions(&ctx.id).join(agent.as_str());
    let inside = write
        .into_iter()
        .chain(read)
        .chain([session])
        .filter_map(|dir: PathBuf| dir.canonicalize().ok())
        .any(|dir| real.starts_with(dir));
    if !inside {
        return Err(ToolError::invalid(format!(
            "{} is outside your folders: write the file in your working directory, or give \
             the text in `content`",
            path.display()
        )));
    }
    let size = real.metadata().map_err(|e| cannot(&e))?.len();
    if size > MAX_DOCUMENT_BYTES as u64 {
        return Err(cannot(&"it is too long for a document"));
    }
    std::fs::read_to_string(&real).map_err(|e| cannot(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUDIT: &str = "# Audit of the API\n\nTwo problems\nwere found.\n\n## Findings\n\n\
                         ### F1 — Slow query\n\nAn index is missing.\n\n```sh\n# not a heading\n```\n\n\
                         ### F10: Big images\n\nCompress them.\n\n## Method\n\nReading.\n";

    #[test]
    fn names_are_safe_files() {
        for (raw, name) in [
            ("audit.md", "audit"),
            ("Cache Audit", "cache-audit"),
            ("review/findings.md", "review-findings"),
            ("../../etc", "etc"),
            ("été 2026", "t-2026"),
        ] {
            assert_eq!(document_name(raw).unwrap(), name, "{raw}");
        }
        for raw in ["", "..", "CON", "com1.md", "…"] {
            assert!(document_name(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn items_are_named_by_document_and_id() {
        let key: ItemKey = "Audit.md#F1".parse().unwrap();
        assert_eq!(key.to_string(), "audit#F1");
        assert!("F1".parse::<ItemKey>().is_err());
        assert!("audit#".parse::<ItemKey>().is_err());
    }

    #[test]
    fn sections_stop_at_the_next_heading_of_their_level() {
        let f1 = item_section(AUDIT, "f1").unwrap();
        assert!(f1.starts_with("### F1"), "{f1}");
        assert!(
            f1.contains("# not a heading") && !f1.contains("F10"),
            "{f1}"
        );
        assert!(item_section(AUDIT, "F2").is_none());
        let findings = named_section(AUDIT, "## Findings").unwrap();
        assert!(findings.contains("F10") && !findings.contains("Method"));
        assert!(named_section(AUDIT, "meth").unwrap().contains("Reading."));
    }

    #[test]
    fn artifacts_describe_themselves() {
        let (title, summary, kind) = describe("audit.md", AUDIT);
        assert_eq!(title, "Audit of the API");
        assert_eq!(summary, "Two problems were found.");
        assert_eq!(kind, DocumentKind::Audit);
        let (title, summary, kind) = describe("plan.md", "1. Print hello");
        assert_eq!((title.as_str(), kind), ("plan", DocumentKind::Plan));
        assert_eq!(summary, "1. Print hello");
    }
}
