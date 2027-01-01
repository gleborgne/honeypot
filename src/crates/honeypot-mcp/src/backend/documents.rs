//! Documents of a task, their items, and notes.

use honeypot_core::{DocumentKind, ItemStatus, TryPlace};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PublishDocumentRequest {
    /// Short name, unique in the task: lowercase letters, digits and `-` (e.g. `cache-audit`).
    pub name: String,
    /// What the document was written for, whatever else it contains. `report`: to sum up work that
    /// was done, even with instructions or next steps in it. `plan`: what will be done. `audit`:
    /// what an examination found. `other`: none of these (ideas, a guide on its own).
    #[serde(default)]
    pub kind: DocumentKind,
    pub title: String,
    /// One or two sentences, the conclusion first.
    pub summary: String,
    /// Markdown file to publish, in one of your folders (not the artifacts folder, where you
    /// cannot write).
    #[serde(default)]
    pub path: Option<String>,
    /// The Markdown text, without a file.
    #[serde(default)]
    pub content: Option<String>,
    /// The heading of each one in the text starts with its id
    /// (`### F1 — Slow query`). Items already declared keep their status.
    #[serde(default)]
    pub items: Vec<DocumentItem>,
    /// Version you read before writing this one. Needed when the user wrote the last one.
    #[serde(default)]
    pub based_on: Option<u32>,
    /// The decisions you leave to the user, 5 at most, only if they change the work. They answer
    /// in the document and you get the answer as a message. Omit it to keep those still open; an
    /// empty list takes them back.
    #[serde(default)]
    pub questions: Option<Vec<AskedQuestion>>,
    /// What only the user can try, 6 at most: a real phone, real agents, their own screen. They
    /// tick each one in a list common to all their tasks. Omit it to keep those still open; an
    /// empty list takes them back.
    #[serde(default)]
    pub tries: Option<Vec<AskedTry>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskedTry {
    /// Short id, unique in the document (e.g. `t1`). Something else to try takes a new id.
    pub id: String,
    /// Where the user has to be: on their `phone`, at their `computer`, or `other`.
    pub place: TryPlace,
    /// The gesture, and what must be seen. One short sentence, in the language of the task.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskedQuestion {
    /// Short id, unique in the document (e.g. `q1`). A new question takes a new id.
    pub id: String,
    /// In one sentence.
    pub text: String,
    /// To choose without the text: what you found, what each answer changes. 2 to 4 sentences.
    #[serde(default)]
    pub why: String,
    /// The answers you propose, 6 at most. The user can always answer in their own words.
    #[serde(default)]
    pub options: Vec<AskedOption>,
    /// The id of the option you would take, if any.
    #[serde(default)]
    pub recommended: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskedOption {
    /// Short id, unique in the question (e.g. `keep`).
    pub id: String,
    /// In a few words.
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocumentItem {
    /// Short id, unique in the document (e.g. `F1`).
    pub id: String,
    /// One line.
    pub title: String,
    /// For example `high`, `medium`, `low`.
    #[serde(default)]
    pub severity: Option<String>,
    /// In a plan: the ids of the items that must be done before this one.
    #[serde(default)]
    pub waits_for: Vec<String>,
    /// In a plan: the files this item will change, as paths from the root of the repository or
    /// globs (`src/pages/**`). HoneyPot offers the user several agents when parts of the plan
    /// share no file.
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PublishedDocument {
    pub name: String,
    pub version: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReadDocumentRequest {
    /// Name of the document. Omit it to list the documents of the task.
    #[serde(default)]
    pub name: Option<String>,
    /// Only the section with this heading.
    #[serde(default)]
    pub section: Option<String>,
    /// Only this item (`F1`): its section, its status and what was said about it.
    #[serde(default)]
    pub item: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateItemRequest {
    /// `<document>#<item>`, e.g. `cache-audit#F1`.
    pub item: String,
    /// `doing`, `done`, `verified` (you checked the work of another agent), `dropped`, or
    /// `todo` to reopen it.
    pub status: ItemStatus,
    /// The proof for `done` (commit, test, file), the reason for `dropped` and `todo`.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateItemsRequest {
    /// The changes, 50 at most.
    pub items: Vec<ItemChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ItemChange {
    /// `<document>#<item>`, e.g. `cache-audit#F1`.
    pub id: String,
    /// As in `update_item`.
    pub status: ItemStatus,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateItemsResponse {
    pub updated: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<RefusedChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RefusedChange {
    pub id: String,
    pub reason: String,
}

/// Who can read a note.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteScope {
    /// The agents of this task (default). Deleted with it.
    #[default]
    Task,
    /// Every task of the project, now and later. Only for what stays true.
    Project,
}

/// Who a note is written for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteAudience {
    /// The other agents (default).
    #[default]
    Agents,
    /// The user too: it also shows in the thread of the task. 600 characters at most.
    Human,
}

/// What a note for the user tells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// Something that counts is done.
    Milestone,
    /// Something to know about, that needs no decision.
    Warning,
    /// Something learned on the way (default).
    #[default]
    Finding,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteNoteRequest {
    /// Short name of the subject (e.g. `cache`). The note is added at its end.
    pub topic: String,
    /// The note (Markdown), short and factual.
    pub text: String,
    #[serde(default)]
    pub scope: NoteScope,
    #[serde(default)]
    pub audience: NoteAudience,
    /// Only for the audience `human`.
    #[serde(default)]
    pub kind: Option<NoteKind>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReadNotesRequest {
    /// Omit it to get every note, or the list of topics when there is a lot.
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub scope: NoteScope,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadNotesResponse {
    pub content: String,
}
