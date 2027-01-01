//! Documents of the task, as agents use them: published once, read in part, with items
//! handled one by one.
//!
//! A document belongs to the task, not to a run: a [`DocumentHost`] (the service) stores the
//! versions, keeps the statuses and enforces the rules. This module holds what the agents see:
//! the index and the rules in their prompt, the reminder at the end of their turn, the excerpts
//! they read, and the Markdown artifacts published by themselves.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use honeypot_core::{
    AgentRef, DocumentKind, DocumentQuestion, DocumentRecord, DocumentTry, ItemCounts, ItemRecord,
    ItemSpec, ItemStatus, QuestionRecord, StepId, TaskId, TryRecord,
};
use serde::{Deserialize, Serialize};

use crate::execution::ctx::{ExecutionCtx, Scope};
use crate::tools::{AgentId, ToolError};

mod code;
mod pictures;
mod reading;

pub(crate) use code::code_of;
pub use pictures::DocumentPicture;
pub(crate) use pictures::gather as gather_pictures;
use reading::document_text;
pub use reading::{describe, excerpt, item_section};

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
    /// Every question it leaves to the human. `None`: those still open stay.
    pub questions: Option<Vec<DocumentQuestion>>,
    /// Everything it leaves the human to try. `None`: those still open stay.
    pub tries: Option<Vec<DocumentTry>>,
    pub step: Option<StepId>,
    /// The code its author works on: a commit, or the id of a tree.
    pub code: Option<String>,
    /// What its text shows, not kept yet.
    pub pictures: Vec<DocumentPicture>,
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
    /// What it asks the human, when the whole document was asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionBrief>,
    /// What it asks the human to try, and what they saw, when the whole document was asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tries: Vec<TryRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionBrief {
    pub id: String,
    pub text: String,
    /// Only once its message was read: until then, the human may still change it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

impl QuestionBrief {
    fn new(asked: &QuestionRecord) -> Self {
        let read = asked.answer.as_ref().is_some_and(|a| a.is_delivered());
        Self {
            id: asked.question.id.clone(),
            text: asked.question.text.clone(),
            answer: asked.answer_words().filter(|_| read),
        }
    }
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

/// The last version of a document: what the journal says about it, and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDocument {
    pub record: DocumentRecord,
    pub text: String,
    /// The text of each item by id, when it is kept apart (the points of the human). `None`:
    /// the headings of the text say where the items are.
    pub item_texts: Option<BTreeMap<String, String>>,
}

/// Stores the documents of the tasks and enforces who may do what. Implemented by the service,
/// injected with [`crate::Engine::set_document_host`].
pub trait DocumentHost: Send + Sync {
    /// What `by` may read. Of the points of the human: those entrusted to its run.
    fn list(&self, by: &DocumentCaller) -> Vec<DocumentBrief>;

    fn read(&self, by: &DocumentCaller, name: &str) -> Result<StoredDocument, ToolError>;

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
// The agents
// ---------------------------------------------------------------------------

/// What every agent is told about sharing its work, whatever its harness.
const RULES: &str = "\
## Sharing your work

The user and the other agents do not read your messages: what matters goes in the documents of \
the task.

- Publish every audit, plan or report with `publish_document`: write it to a file in the folder \
of the drafts (below), then give its `path` and a summary of one or two sentences. When it lists points to handle, declare them as \
`items` (`F1`, `F2`…) and start the heading of each one with its id.
- When you finish a request that changed or found something, publish what you did with the kind \
`report`, whatever its name: the last report is what the user reads first when they come back to \
the task. Its `summary` alone must tell them the result, and what is left for them to do. For a \
follow-up on the same subject, publish the same name again: it makes a new version.
- One request, one report: never a second document that sums up the first. When your step must give \
`summary.md`, that file is the report.
- The parts of a report, in this order, only those with something to say: the result, in two \
sentences; what is new since the last version, when there was one; what the user has to do, 3 lines \
at most; the proofs; the details. For a new version, write the whole text again as things stand \
now: no layer on top of the old one, no story of the corrections.
- Do not write whether the work is committed, merged or pushed: HoneyPot shows it beside the \
report, and keeps it up to date.
- The purpose of a document gives its kind, not all that it contains: written to sum up work that \
was done, it is a `report`, even when it also holds a procedure, next steps or open questions.
- The user often reads your documents on a phone, about 390 px wide. A table: 3 columns at most, \
a few words per cell; otherwise one heading and a short list per entry. Keep lines of code short.
- Show rather than tell: the smallest visual that makes the point clear, next to the text it \
supports. A Mermaid diagram for a flow (`flowchart TD`, about 8 boxes, no gantt), a short `diff` \
block for a change, a file tree for a layout, a table for figures. None that only decorates.
- Prove what you produced. A screen you changed: a screenshot after, and before when you can, \
cropped to what matters. Anything else: the command and the end of its output. No proof possible: \
say why, and never make one up. No password or private data in a picture.
- A picture (PNG, JPEG, GIF, WebP): save it next to the draft and write `![what it \
shows](name.png)` on its own line. HoneyPot keeps it with the document and shows it there. \
Never write base64.
- A decision your document leaves to the user goes in its `questions`, not only in the text: they \
answer there, and you get the answer as a message. Give `recommended` only when you have an opinion.
- What only the user can try (a real phone, real agents, their own screen) goes in the `tries` of \
your report, one gesture and what must be seen each: never write \"not tried on a real phone\" in \
the text. They find all of them in one list, and what goes wrong comes back as a point.
- Items you handle: `update_items` (several in one call; `update_item` for one) to `doing` when \
you start one, then to `done` (with a short proof) or `dropped` (with the reason) before you \
start the next one. Never all of them at the end: the user follows the work there.
- The points the user entrusts to you come in your task or in a message. They are items of the \
document `task-points`: follow each one the same way (`update_items` with \
`task-points#<number>`), do not copy them in a plan of yours. Never leave one without an answer: \
the user checks each of them. When there are several, read them all first and cut the work in \
the way that is the most efficient: points that overlap are done together.
- `write_note` for facts useful to the other agents. For the few things the person would want to \
know before the end, add the audience `human` with a kind: `milestone`, `warning` or `finding`. \
It is never required.
- `propose_memory` when you learn something that every future agent of the project must know and \
that the code does not say: a rule of the user, a trap that cost you time. It must still be true \
in a month. The user keeps it or not. Rarely: one or two facts in a whole task, often none.
";

/// For an agent whose harness may not give a to-do list.
const REPORTED_PROGRESS: &str = "\
- The user follows your steps. For work in several steps, call `report_progress` as soon as you \
know them, with `current` 1, the titles of all the `steps`, and a `name` of two to four words that \
says what you work on, in the language of the task. When the user asked for several points, a \
step is a point, or the points you do together.
- Give each step a title that names the work itself (e.g. Fix the versions screen). When you \
start another step, report its number and the previous step's short `result` (e.g. 246 tests \
passed, 0 failed). Repeat the last step's number with its result before you end. Give the new \
`steps` when the plan changes or a new request starts. If your harness shows its own to-do \
list, use that list.
- The user already sees the tools you use and the files you change: do not report them.
";

/// For an agent whose harness normally gives its to-do list.
const SHOWN_PROGRESS: &str = "\
- The user already sees the tools you use, the files you change and your to-do list: do not \
report them. For work in several steps, keep that list up to date.
- Say who you are, once, as soon as you know what the work is: call `report_progress` with \
`current` 1 and a `name` of two to four words that says what you work on, in the language of the \
task. The user sees this name instead of your id. If your harness has no list for a new \
request, report the titles of its steps and give a short `result` when you move to the next \
one. Repeat the last step's number to give its result before you end.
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
        // The agent has no id yet: what it may read is what its run may.
        let documents = host.list(&self.document_caller(&AgentId::from("")));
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
        if let Some(host) = self.services.task_host() {
            out.push_str(&host.memory_index(&self.project));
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
        out.push_str(&format!(
            "- Files that are not part of the code (a report before you publish it, a draft) go \
             in `{}`. The artifacts folder is read-only for you, even with full access: only \
             `write_artifact` writes there.\n",
            self.folder.run_drafts(&self.id).display()
        ));
        out.push_str(if shows_its_plan {
            SHOWN_PROGRESS
        } else {
            REPORTED_PROGRESS
        });
        out.push('\n');
        out
    }

    /// Where an agent may have left a picture: beside `draft`, in the drafts, where it works, and
    /// beside its `task.md`.
    pub(crate) fn picture_folders(&self, agent: &AgentId, draft: Option<&Path>) -> Vec<PathBuf> {
        let places = self.with_agent(agent, |e| {
            [
                e.workdir.clone(),
                e.scope.artifacts.root_dir().to_path_buf(),
            ]
        });
        let beside = draft.and_then(Path::parent).map(Path::to_path_buf);
        beside
            .into_iter()
            .chain([self.folder.run_drafts(&self.id)])
            .chain(places.into_iter().flatten())
            .collect()
    }

    /// Publishes an artifact the human can read as a document of the task; the error says why
    /// it is not one. `None`: there is nothing to publish to.
    pub(crate) fn publish_artifact(
        &self,
        agent: &AgentId,
        scope: &Scope,
        name: &str,
        content: &[u8],
        step: &StepId,
        code: Option<String>,
    ) -> Option<Result<Published, ToolError>> {
        let host = self.services.document_host()?;
        let text = match document_text(name, content) {
            Ok(text) => text,
            Err(why) => return Some(Err(ToolError::invalid(why))),
        };
        let (title, summary, kind) = describe(name, text);
        // The step needs the artifact, with or without its pictures.
        let folders = self.picture_folders(agent, None);
        let (text, pictures) = pictures::gather(self, agent, &folders, text)
            .unwrap_or_else(|_| (text.to_owned(), Vec::new()));
        let new = NewDocument {
            name: scope.artifacts.journal_name(name),
            kind,
            title,
            summary,
            text,
            pictures,
            artifact: true,
            step: Some(step.clone()),
            code,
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
             it to `doing` with `update_items`. Otherwise say which step you are at with \
             `report_progress`."
                .to_owned()
        } else {
            let items: Vec<String> = open
                .iter()
                .map(|(key, title)| format!("- `{key}` ({title})"))
                .collect();
            format!(
                "The user sees you on:\n\n{}\n\nSet what is finished to `done` with a short proof \
                 (`update_items`), and what you work on now to `doing`. If this is still right, \
                 say which step of it you are at with `report_progress`.",
                items.join("\n")
            )
        };
        Some(format!(
            "HoneyPot (automatic message): {actions} actions and {minutes} min without news of \
             your progress. The user follows it on the screen.\n\n{shown}\n\nDo it now, then go on \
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
        if self.resolved.read_only {
            return (!missing.is_empty()).then(|| {
                "You did not give your opinion: call `submit_verdict` now, with your remarks. \
                 HoneyPot asks only once more; without it, the review fails."
                    .to_owned()
            });
        }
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
                     (`update_items`)"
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
         `read_document` (`name` and `item`), then report on it with `update_items`:\n\n",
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
    let real = own_file(ctx, agent, &path)?;
    let size = real.metadata().map_err(|e| cannot(&e))?.len();
    if size > MAX_DOCUMENT_BYTES as u64 {
        return Err(cannot(&"it is too long for a document"));
    }
    std::fs::read_to_string(&real).map_err(|e| cannot(&e))
}

/// The real path of a file an agent names, when it is in its folders.
fn own_file(ctx: &ExecutionCtx, agent: &AgentId, path: &Path) -> Result<PathBuf, ToolError> {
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
            "{} is outside your folders: write the file in {}, or give the text in `content`",
            path.display(),
            ctx.folder.run_drafts(&ctx.id).display()
        )));
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
