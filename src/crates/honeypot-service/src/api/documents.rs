//! Documents of a task and the notes of its agents (spec §8).
//!
//! The service is the [`DocumentHost`] of the engine: it stores the versions, journals who did
//! what, and enforces who may rewrite a text or change an item. The human goes through the HTTP
//! routes, with the same storage and fewer rules.
//!
//! The human may also edit `documents/<name>.md` with any editor: a file that no longer matches
//! the last version becomes a new version, by the human.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path as FsPath;
use std::sync::{Arc, Weak};

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::projection::TaskState;
use honeypot_core::{
    Actor, AgentRef, DocumentKind, DocumentRecord, ExecutionId, ItemCounts, ItemEntry, ItemRecord,
    ItemSpec, ItemStatus, TaskEvent, TaskId,
};
use honeypot_engine::documents::{MAX_DOCUMENT_BYTES, document_name, excerpt, item_section};
use honeypot_engine::notes;
use honeypot_engine::tools::ToolError;
use honeypot_engine::{
    DocumentBrief, DocumentCaller, DocumentHost, ItemKey, NewDocument, Published,
};
use honeypot_harness::UserMessage;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::runs::api_to_tool;
use super::{ApiJson, ApiQuery, task_id};
use crate::AppState;
use crate::core::{Core, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

/// Replaces a file in one go.
fn write_file(path: &FsPath, text: &str) -> ApiResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(ApiError::internal)?;
    }
    let temp = path.with_extension("md.tmp");
    std::fs::write(&temp, text).map_err(ApiError::internal)?;
    std::fs::rename(&temp, path).map_err(ApiError::internal)
}

/// An editor that only changed the line endings changed nothing.
fn same_text(a: &str, b: &str) -> bool {
    a == b || a.lines().eq(b.lines())
}

/// Files first, journal last: a version that is journaled always has its text.
fn store_version(
    core: &Core,
    task: &TaskId,
    runtime: &TaskRuntime,
    by: Actor,
    version: u32,
    new: NewDocument,
) -> ApiResult<()> {
    write_file(
        &runtime.folder.document_version(&new.name, version),
        &new.text,
    )?;
    write_file(&runtime.folder.document(&new.name), &new.text)?;
    let event = TaskEvent::DocumentPublished {
        document: new.name,
        kind: new.kind,
        title: new.title,
        summary: new.summary,
        version,
        by,
        items: new.items,
    };
    core.append_task(task, event)?;
    Ok(())
}

/// Takes in what the human changed in the files. The caller holds the lock of the documents.
fn adopt_edits(core: &Core, task: &TaskId, runtime: &TaskRuntime) -> ApiResult<TaskState> {
    let state = runtime.state();
    if state.deleting {
        return Err(super::tasks::unknown_task(task));
    }
    let mut changed = false;
    for (name, record) in &state.documents {
        let latest = runtime.folder.document(name);
        let version = runtime.folder.document_version(name, record.version);
        let Ok(known) = std::fs::read_to_string(&version) else {
            tracing::warn!(document = %name, version = record.version, "a version has no text");
            continue;
        };
        let text = match std::fs::read_to_string(&latest) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                write_file(&latest, &known)?;
                continue;
            }
            // Being written, or not text any more: the last version stands.
            Err(e) => {
                tracing::warn!(document = %name, error = %e, "cannot read a document");
                continue;
            }
        };
        if same_text(&text, &known) || text.len() > MAX_DOCUMENT_BYTES {
            continue;
        }
        let new = NewDocument {
            name: name.clone(),
            kind: record.kind,
            title: record.title.clone(),
            summary: record.summary.clone(),
            text,
            ..NewDocument::default()
        };
        store_version(core, task, runtime, Actor::Human, record.version + 1, new)?;
        changed = true;
    }
    Ok(if changed { runtime.state() } else { state })
}

fn text_of(runtime: &TaskRuntime, name: &str, version: u32) -> ApiResult<String> {
    std::fs::read_to_string(runtime.folder.document_version(name, version)).map_err(|e| {
        match e.kind() {
            std::io::ErrorKind::NotFound => ApiError::not_found(
                "unknown_document_version",
                format!("the document {name} has no version {version}"),
            ),
            _ => ApiError::internal(e),
        }
    })
}

// ---------------------------------------------------------------------------
// Agents
// ---------------------------------------------------------------------------

/// The agent that created `agent`; for the first ones of a run, the agent that started it.
fn parent_of(core: &Core, task: &TaskId, agent: &AgentRef) -> Option<AgentRef> {
    let agents = core.engine.agents(&agent.execution);
    if let Some(parent) = agents
        .into_iter()
        .find(|a| a.id.as_str() == agent.agent)
        .and_then(|a| a.parent)
    {
        return Some(AgentRef {
            execution: agent.execution.clone(),
            agent: parent.to_string(),
        });
    }
    let board = core.board();
    let run = board.tasks.get(task)?.execution(&agent.execution)?;
    run.origin.as_ref().map(|origin| AgentRef {
        execution: origin.execution.clone(),
        agent: origin.agent.clone(),
    })
}

/// `agent`, then those above it, nearest first.
fn line_of(core: &Core, task: &TaskId, agent: &AgentRef) -> Vec<AgentRef> {
    let mut line = vec![agent.clone()];
    while let Some(parent) = parent_of(core, task, line.last().unwrap_or(agent)) {
        // A damaged journal could hold a cycle.
        if line.contains(&parent) {
            break;
        }
        line.push(parent);
    }
    line
}

fn is_live(core: &Core, agent: &AgentRef) -> bool {
    core.engine
        .agents(&agent.execution)
        .iter()
        .any(|a| a.id.as_str() == agent.agent && a.status.is_live())
}

/// While `owner` is alive, only itself and the agents above it decide about its work.
fn may_decide(core: &Core, by: &DocumentCaller, owner: &AgentRef) -> bool {
    !is_live(core, owner) || line_of(core, &by.task, owner).contains(&by.agent)
}

// ---------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------

fn unknown_document(state: &TaskState, name: &str) -> ApiError {
    let known: Vec<&str> = state.documents.keys().map(String::as_str).collect();
    ApiError::not_found(
        "unknown_document",
        format!(
            "no document {name:?} in this task (documents: {})",
            known.join(", ")
        ),
    )
}

fn document<'a>(state: &'a TaskState, name: &str) -> ApiResult<&'a DocumentRecord> {
    state
        .documents
        .get(name)
        .ok_or_else(|| unknown_document(state, name))
}

fn item<'a>(state: &'a TaskState, key: &ItemKey) -> ApiResult<&'a ItemRecord> {
    let record = document(state, &key.document)?;
    record
        .items
        .iter()
        .find(|i| i.id.eq_ignore_ascii_case(&key.item))
        .ok_or_else(|| {
            let known: Vec<&str> = record.items.iter().map(|i| i.id.as_str()).collect();
            ApiError::not_found(
                "unknown_item",
                format!("no item {key} (its items: {})", known.join(", ")),
            )
        })
}

fn name_of(raw: &str) -> ApiResult<String> {
    document_name(raw).map_err(|e| ApiError::invalid("invalid_document", e.message))
}

fn check_content(new: &NewDocument) -> ApiResult<()> {
    let invalid = |message: &str| Err(ApiError::invalid("invalid_document", message));
    if new.title.trim().is_empty() {
        return invalid("the title is empty");
    }
    if new.text.trim().is_empty() {
        return invalid("the text is empty");
    }
    if new.text.len() > MAX_DOCUMENT_BYTES {
        return invalid("the document is too long: split it");
    }
    let mut ids = BTreeSet::new();
    for item in &new.items {
        let id = item.id.as_str();
        if id.is_empty() || id.len() > 64 || id.contains(|c: char| c == '#' || c.is_whitespace()) {
            return Err(ApiError::invalid(
                "invalid_document",
                format!("{id:?} cannot be the id of an item: use something like `F1`"),
            ));
        }
        if item.title.trim().is_empty() {
            return Err(ApiError::invalid(
                "invalid_document",
                format!("the item {id} has no title"),
            ));
        }
        if !ids.insert(id.to_ascii_lowercase()) {
            return Err(ApiError::invalid(
                "invalid_document",
                format!("two items have the id {id}"),
            ));
        }
    }
    Ok(())
}

/// Items as journaled: an id that exists keeps its spelling.
fn normalized(items: Vec<ItemSpec>, current: Option<&DocumentRecord>) -> Vec<ItemSpec> {
    let known = |id: &str| {
        current?
            .items
            .iter()
            .find(|i| i.id.eq_ignore_ascii_case(id))
            .map(|i| i.id.clone())
    };
    items
        .into_iter()
        .map(|spec| ItemSpec {
            id: known(&spec.id).unwrap_or(spec.id),
            title: spec.title.trim().to_owned(),
            severity: spec.severity,
        })
        .collect()
}

/// Nothing to journal: the same document is published again.
fn is_same(record: &DocumentRecord, new: &NewDocument, text: &str) -> bool {
    record.kind == new.kind
        && record.title == new.title
        && record.summary == new.summary
        && new.items.iter().all(|spec| {
            record.item(&spec.id).is_some_and(|i| {
                i.title == spec.title && (spec.severity.is_none() || i.severity == spec.severity)
            })
        })
        && same_text(text, &new.text)
}

fn refused(message: impl Into<String>) -> ApiError {
    ApiError::conflict("document_refused", message)
}

fn stale(record: &DocumentRecord, message: String) -> ApiError {
    ApiError::conflict("document_changed", message).with("current_version", record.version)
}

/// What an agent may not do to an existing text.
fn check_rewrite(
    core: &Core,
    by: &DocumentCaller,
    new: &NewDocument,
    record: &DocumentRecord,
) -> ApiResult<()> {
    let (name, version) = (&new.name, record.version);
    if new.based_on.is_some_and(|v| v != version) {
        return Err(stale(
            record,
            format!("`{name}` is now at version {version}: read it, then publish on top of it"),
        ));
    }
    if record.updated_by == Actor::Human && new.based_on.is_none() {
        return Err(stale(
            record,
            format!(
                "the human wrote version {version} of `{name}`: read it, keep what they changed, \
                 then publish with `based_on: {version}`"
            ),
        ));
    }
    let owner = record.updated_by.agent().or(record.author.agent());
    if let Some(owner) = owner
        && !may_decide(core, by, owner)
    {
        return Err(refused(format!(
            "`{name}` belongs to {}, which still works on it: send it a message, or publish \
             yours under another name",
            owner.agent
        )));
    }
    Ok(())
}

/// The status an agent wants to give to an item, and who is then in charge.
fn check_status(
    core: &Core,
    by: &DocumentCaller,
    key: &ItemKey,
    item: &ItemRecord,
    status: ItemStatus,
    note: Option<&str>,
) -> ApiResult<Option<AgentRef>> {
    let need = |what: &str| {
        if note.is_some() {
            Ok(())
        } else {
            Err(ApiError::invalid("note_required", what))
        }
    };
    let me = Actor::Agent(by.agent.clone());
    if status == ItemStatus::Verified {
        if item.status != ItemStatus::Done {
            return Err(refused(format!(
                "`{key}` is `{}`: only a `done` item can be verified",
                item.status.as_str()
            )));
        }
        if item.done_by.as_ref() == Some(&me) || item.agent.as_ref() == Some(&by.agent) {
            return Err(refused(format!(
                "you did `{key}`: another agent or the human has to verify it"
            )));
        }
        return Ok(None);
    }
    // Whoever checks a finished item may send it back.
    let sent_back = item.status == ItemStatus::Done && status == ItemStatus::Todo;
    if let Some(owner) = &item.agent
        && !sent_back
        && !may_decide(core, by, owner)
    {
        return Err(refused(format!(
            "`{key}` is in the hands of {}: send it a message instead",
            owner.agent
        )));
    }
    match status {
        ItemStatus::Done => need("say what was done in `note`, with a short proof")?,
        ItemStatus::Dropped => need("give the reason in `note`")?,
        ItemStatus::Todo => need("say in `note` what remains to do")?,
        ItemStatus::Doing if item.status.is_handled() => need("say in `note` why it starts again")?,
        ItemStatus::Doing | ItemStatus::Verified => {}
    }
    // Somebody who starts an item nobody works on takes it.
    let free = item.agent.as_ref().is_none_or(|a| !is_live(core, a));
    Ok((status == ItemStatus::Doing && free).then(|| by.agent.clone()))
}

fn clean(note: Option<String>) -> Option<String> {
    note.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
}

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

struct Host {
    core: Weak<Core>,
}

/// Injects the host into the engine (at startup).
pub(crate) fn install(core: &Arc<Core>) {
    core.engine.set_document_host(Arc::new(Host {
        core: Arc::downgrade(core),
    }));
}

impl Host {
    /// Runs `f` with the documents of the task up to date, one caller at a time.
    fn with<T>(
        &self,
        task: &TaskId,
        f: impl FnOnce(&Core, &TaskRuntime, &TaskState) -> ApiResult<T>,
    ) -> Result<T, ToolError> {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| ToolError::refused("the service is stopping"))?;
        with_documents(&core, task, |runtime, state| f(&core, runtime, state)).map_err(api_to_tool)
    }
}

fn with_documents<T>(
    core: &Core,
    task: &TaskId,
    f: impl FnOnce(&TaskRuntime, &TaskState) -> ApiResult<T>,
) -> ApiResult<T> {
    let runtime = core.task(task)?;
    let _guard = lock(&runtime.documents);
    let state = adopt_edits(core, task, &runtime)?;
    f(&runtime, &state)
}

/// What the concierge of the task reads: one document or a part of it; the list without a name.
pub(crate) fn part(
    core: &Core,
    task: &TaskId,
    name: Option<&str>,
    section: Option<&str>,
    item: Option<&str>,
) -> ApiResult<serde_json::Value> {
    with_documents(core, task, |runtime, state| {
        let view = match name {
            None => serde_json::to_value(briefs(state)),
            Some(name) => {
                let name = name_of(name)?;
                let record = document(state, &name)?;
                let text = text_of(runtime, &name, record.version)?;
                let found = excerpt(name, record, &text, section, item)
                    .map_err(|e| ApiError::invalid("invalid_document", e.message))?;
                serde_json::to_value(found)
            }
        };
        view.map_err(ApiError::internal)
    })
}

/// The stored name and the current text of a document.
pub(crate) fn text(core: &Core, task: &TaskId, name: &str) -> ApiResult<(String, String)> {
    with_documents(core, task, |runtime, state| {
        let name = name_of(name)?;
        let version = document(state, &name)?.version;
        let text = text_of(runtime, &name, version)?;
        Ok((name, text))
    })
}

fn briefs(state: &TaskState) -> Vec<DocumentBrief> {
    let documents = state.documents.iter();
    documents
        .map(|(name, d)| DocumentBrief {
            name: name.clone(),
            kind: d.kind,
            title: d.title.clone(),
            summary: d.summary.clone(),
            version: d.version,
            items: d.counts(),
        })
        .collect()
}

impl DocumentHost for Host {
    fn list(&self, task: &TaskId) -> Vec<DocumentBrief> {
        self.with(task, |_, _, state| Ok(briefs(state)))
            .unwrap_or_default()
    }

    fn read(&self, task: &TaskId, name: &str) -> Result<(DocumentRecord, String), ToolError> {
        self.with(task, |_, runtime, state| {
            let name = name_of(name)?;
            let record = document(state, &name)?;
            Ok((record.clone(), text_of(runtime, &name, record.version)?))
        })
    }

    fn publish(&self, by: &DocumentCaller, new: NewDocument) -> Result<Published, ToolError> {
        self.with(&by.task, |core, runtime, state| {
            publish_for_agent(core, runtime, state, by, new)
        })
    }

    fn update_item(
        &self,
        by: &DocumentCaller,
        key: &ItemKey,
        status: ItemStatus,
        note: Option<String>,
    ) -> Result<(), ToolError> {
        self.with(&by.task, |core, _, state| {
            let found = item(state, key)?;
            let note = clean(note);
            let agent = check_status(core, by, key, found, status, note.as_deref())?;
            let event = TaskEvent::ItemUpdated {
                document: key.document.clone(),
                item: found.id.clone(),
                status,
                by: Actor::Agent(by.agent.clone()),
                note,
                agent,
            };
            core.append_task(&by.task, event).map(|_| ())
        })
    }

    fn assignable(&self, by: &DocumentCaller, items: &[ItemKey]) -> Result<Vec<String>, ToolError> {
        self.with(&by.task, |core, _, state| {
            items
                .iter()
                .map(|key| check_assign(core, by, state, key).map(|i| i.title.clone()))
                .collect()
        })
    }

    fn assign(
        &self,
        by: &DocumentCaller,
        to: &AgentRef,
        items: &[ItemKey],
    ) -> Result<(), ToolError> {
        self.with(&by.task, |core, _, state| {
            let mut ids = Vec::new();
            for key in items {
                ids.push(check_assign(core, by, state, key)?.id.clone());
            }
            for (key, item) in items.iter().zip(ids) {
                let event = TaskEvent::ItemUpdated {
                    document: key.document.clone(),
                    item,
                    status: ItemStatus::Doing,
                    by: Actor::Agent(by.agent.clone()),
                    note: None,
                    agent: Some(to.clone()),
                };
                core.append_task(&by.task, event)?;
            }
            Ok(())
        })
    }

    fn unfinished(&self, agent: &DocumentCaller) -> Vec<(ItemKey, String)> {
        self.with(&agent.task, |_, _, state| {
            let mut out = Vec::new();
            for (name, record) in &state.documents {
                for item in &record.items {
                    if item.status == ItemStatus::Doing && item.agent.as_ref() == Some(&agent.agent)
                    {
                        let key = ItemKey {
                            document: name.clone(),
                            item: item.id.clone(),
                        };
                        out.push((key, item.title.clone()));
                    }
                }
            }
            Ok(out)
        })
        .unwrap_or_default()
    }
}

fn check_assign<'a>(
    core: &Core,
    by: &DocumentCaller,
    state: &'a TaskState,
    key: &ItemKey,
) -> ApiResult<&'a ItemRecord> {
    let found = item(state, key)?;
    if found.status.is_handled() {
        return Err(refused(format!(
            "`{key}` is already `{}`: set it back to `todo` first, with the reason",
            found.status.as_str()
        )));
    }
    if let Some(owner) = &found.agent
        && !may_decide(core, by, owner)
    {
        return Err(refused(format!(
            "`{key}` is already in the hands of {}",
            owner.agent
        )));
    }
    Ok(found)
}

fn publish_for_agent(
    core: &Core,
    runtime: &TaskRuntime,
    state: &TaskState,
    by: &DocumentCaller,
    mut new: NewDocument,
) -> ApiResult<Published> {
    if new.artifact {
        // Two runs of one task often use the same recipe, so the same names.
        let board = core.board();
        let origin = board
            .tasks
            .get(&by.task)
            .and_then(|t| t.execution(&by.agent.execution))
            .and_then(|run| run.origin.as_ref());
        if let Some(origin) = origin {
            new.name = format!("{}-{}", origin.key, new.name);
        }
    }
    new.name = name_of(&new.name)?;
    new.title = new.title.trim().to_owned();
    new.summary = new.summary.trim().to_owned();
    check_content(&new)?;
    if new.summary.is_empty() && !new.artifact {
        return Err(ApiError::invalid(
            "invalid_document",
            "the summary is empty: one or two sentences for whoever does not open the document",
        ));
    }
    let current = state.documents.get(&new.name);
    new.items = normalized(new.items, current);
    let version = match current {
        None => 1,
        Some(record) => {
            let text = text_of(runtime, &new.name, record.version)?;
            if is_same(record, &new, &text) {
                return Ok(Published {
                    name: new.name,
                    version: record.version,
                });
            }
            check_rewrite(core, by, &new, record)?;
            record.version + 1
        }
    };
    let name = new.name.clone();
    let author = Actor::Agent(by.agent.clone());
    store_version(core, &by.task, runtime, author, version, new)?;
    Ok(Published { name, version })
}

// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

/// Who did something, with the names the human knows.
#[derive(Debug, Clone, Serialize)]
pub struct ActorView {
    #[serde(flatten)]
    actor: Actor,
    /// Name of the agent definition.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Short name its parent gave it.
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    /// The agent is not finished.
    live: bool,
}

/// Names of the agents met while building an answer; each run is read once.
struct Names<'a> {
    core: &'a Core,
    runs: HashMap<ExecutionId, BTreeMap<String, (String, Option<String>)>>,
}

impl<'a> Names<'a> {
    fn new(core: &'a Core) -> Self {
        Self {
            core,
            runs: HashMap::new(),
        }
    }

    fn view(&mut self, actor: &Actor) -> ActorView {
        let mut view = ActorView {
            actor: actor.clone(),
            name: None,
            label: None,
            live: false,
        };
        let Some(agent) = actor.agent() else {
            return view;
        };
        let agents = self.runs.entry(agent.execution.clone()).or_insert_with(|| {
            match self.core.exec_state(&agent.execution) {
                Some(state) => state
                    .agents
                    .into_iter()
                    .map(|(id, a)| (id, (a.name, a.label)))
                    .collect(),
                None => BTreeMap::new(),
            }
        });
        if let Some((name, label)) = agents.get(&agent.agent) {
            view.name = Some(name.clone());
            view.label.clone_from(label);
        }
        view.live = is_live(self.core, agent);
        view
    }
}

#[derive(Serialize)]
pub struct DocumentView {
    name: String,
    kind: DocumentKind,
    title: String,
    summary: String,
    version: u32,
    author: ActorView,
    updated_by: ActorView,
    created_at: Timestamp,
    updated_at: Timestamp,
    counts: ItemCounts,
}

impl DocumentView {
    fn new(names: &mut Names<'_>, name: &str, d: &DocumentRecord) -> Self {
        Self {
            name: name.to_owned(),
            kind: d.kind,
            title: d.title.clone(),
            summary: d.summary.clone(),
            version: d.version,
            author: names.view(&d.author),
            updated_by: names.view(&d.updated_by),
            created_at: d.created_at,
            updated_at: d.updated_at,
            counts: d.counts(),
        }
    }
}

#[derive(Serialize)]
pub struct EntryView {
    at: Timestamp,
    by: ActorView,
    /// The new status; absent for a comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<ItemStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Serialize)]
pub struct ItemView {
    id: String,
    title: String,
    severity: Option<String>,
    status: ItemStatus,
    /// The agent in charge.
    agent: Option<ActorView>,
    done_by: Option<ActorView>,
    log: Vec<EntryView>,
    updated_at: Timestamp,
    /// What the document says about it (Markdown); `null` when no heading names it.
    section: Option<String>,
}

impl ItemView {
    fn new(names: &mut Names<'_>, item: &ItemRecord, text: &str) -> Self {
        let mut entry = |e: &ItemEntry| EntryView {
            at: e.at,
            by: names.view(&e.by),
            status: e.status,
            text: e.text.clone(),
        };
        let log = item.log.iter().map(&mut entry).collect();
        let agent = item.agent.clone().map(Actor::Agent);
        Self {
            id: item.id.clone(),
            title: item.title.clone(),
            severity: item.severity.clone(),
            status: item.status,
            agent: agent.map(|a| names.view(&a)),
            done_by: item.done_by.as_ref().map(|a| names.view(a)),
            log,
            updated_at: item.updated_at,
            section: item_section(text, &item.id).map(str::to_owned),
        }
    }
}

#[derive(Serialize)]
pub struct DocumentDetail {
    #[serde(flatten)]
    document: DocumentView,
    /// Version of `text`: the last one unless asked otherwise.
    shown_version: u32,
    text: String,
    items: Vec<ItemView>,
}

fn detail(
    core: &Core,
    runtime: &TaskRuntime,
    state: &TaskState,
    name: &str,
    version: Option<u32>,
) -> ApiResult<DocumentDetail> {
    let record = document(state, name)?;
    let shown_version = version.unwrap_or(record.version);
    let text = text_of(runtime, name, shown_version)?;
    let mut names = Names::new(core);
    Ok(DocumentDetail {
        document: DocumentView::new(&mut names, name, record),
        shown_version,
        items: record
            .items
            .iter()
            .map(|item| ItemView::new(&mut names, item, &text))
            .collect(),
        text,
    })
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

/// `GET /tasks/{t}/documents`, the last changed first.
pub async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<DocumentView>>> {
    let core = &state.core;
    with_documents(core, &task_id(task), |_, state| {
        let mut names = Names::new(core);
        let mut views: Vec<DocumentView> = state
            .documents
            .iter()
            .map(|(name, d)| DocumentView::new(&mut names, name, d))
            .collect();
        views.sort_by_key(|d| std::cmp::Reverse(d.updated_at));
        Ok(Json(views))
    })
}

#[derive(Debug, Default, Deserialize)]
pub struct VersionQuery {
    #[serde(default)]
    version: Option<u32>,
}

/// `GET /tasks/{t}/documents/{name}[?version=n]`.
pub async fn get(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiQuery(query): ApiQuery<VersionQuery>,
) -> ApiResult<Json<DocumentDetail>> {
    let core = &state.core;
    with_documents(core, &task_id(task), |runtime, state| {
        detail(core, runtime, state, &name_of(&name)?, query.version).map(Json)
    })
}

/// Largest body of `PUT /tasks/{t}/documents/{name}`: the text, escaped as JSON.
pub const BODY_LIMIT: usize = 3 * MAX_DOCUMENT_BYTES;

#[derive(Deserialize)]
pub struct WriteDocument {
    content: String,
    /// Kept when absent; required for a new document.
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    kind: Option<DocumentKind>,
    /// The version the human edited. Required when the document exists.
    #[serde(default)]
    based_on: Option<u32>,
}

/// `PUT /tasks/{t}/documents/{name}`: the human writes a document or edits one.
pub async fn put(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<WriteDocument>,
) -> ApiResult<Json<DocumentDetail>> {
    let core = &state.core;
    let task = task_id(task);
    with_documents(core, &task, |runtime, state| {
        let name = name_of(&name)?;
        let current = state.documents.get(&name);
        if let Some(record) = current
            && body.based_on != Some(record.version)
        {
            return Err(stale(
                record,
                format!("the document {name} is at version {}", record.version),
            ));
        }
        let kept = |new: Option<String>, old: Option<&String>| {
            clean(new).or_else(|| old.cloned()).unwrap_or_default()
        };
        let new = NewDocument {
            kind: body
                .kind
                .or(current.map(|r| r.kind))
                .unwrap_or(DocumentKind::Other),
            title: kept(body.title, current.map(|r| &r.title)),
            summary: kept(body.summary, current.map(|r| &r.summary)),
            text: body.content,
            name,
            ..NewDocument::default()
        };
        check_content(&new)?;
        let same = match current {
            Some(record) => {
                let text = text_of(runtime, &new.name, record.version)?;
                is_same(record, &new, &text)
            }
            None => false,
        };
        let name = new.name.clone();
        if !same {
            let version = current.map_or(1, |r| r.version + 1);
            store_version(core, &task, runtime, Actor::Human, version, new)?;
        }
        detail(core, runtime, &runtime.state(), &name, None).map(Json)
    })
}

/// Tells the agent in charge what the human says about an item; when it is over, the nearest
/// one above it that still works, then the author of the document.
fn tell(core: &Core, task: &TaskId, key: &ItemKey, text: &str) -> Option<AgentRef> {
    let state = core.task(task).ok()?.state();
    let record = document(&state, &key.document).ok()?;
    let item = record.item(&key.item)?;
    let message = format!(
        "The human says about the item `{key}` ({}), now `{}`:\n\n{text}",
        item.title,
        item.status.as_str()
    );
    let first = [
        item.agent.as_ref(),
        record.updated_by.agent(),
        record.author.agent(),
    ];
    first
        .into_iter()
        .flatten()
        .flat_map(|agent| line_of(core, task, agent))
        .find(|agent| {
            let sent = core.engine.send_message(
                &agent.execution,
                &agent.agent,
                UserMessage::text(message.clone()),
            );
            sent.is_ok()
        })
}

#[derive(Serialize)]
pub struct ItemChanged {
    /// The agent that got the message; `null` when nobody works on it any more.
    delivered_to: Option<ActorView>,
    document: DocumentDetail,
}

fn item_changed(
    core: &Core,
    task: &TaskId,
    key: &ItemKey,
    message: Option<&str>,
) -> ApiResult<Json<ItemChanged>> {
    let told = message.and_then(|text| tell(core, task, key, text));
    let document = with_documents(core, task, |runtime, state| {
        detail(core, runtime, state, &key.document, None)
    })?;
    Ok(Json(ItemChanged {
        delivered_to: told.map(|a| Names::new(core).view(&Actor::Agent(a))),
        document,
    }))
}

#[derive(Deserialize)]
pub struct ItemBody {
    status: ItemStatus,
    #[serde(default)]
    note: Option<String>,
}

/// `POST /tasks/{t}/documents/{name}/items/{item}`: the human decides about an item.
pub async fn set_item(
    State(state): State<AppState>,
    Path((task, name, id)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<ItemBody>,
) -> ApiResult<Json<ItemChanged>> {
    let core = &state.core;
    let task = task_id(task);
    let note = clean(body.note);
    if body.status == ItemStatus::Dropped && note.is_none() {
        return Err(ApiError::invalid("note_required", "give the reason"));
    }
    let key = with_documents(core, &task, |_, state| {
        let key = key_of(state, &name, id)?;
        let event = TaskEvent::ItemUpdated {
            document: key.document.clone(),
            item: key.item.clone(),
            status: body.status,
            by: Actor::Human,
            note: note.clone(),
            agent: None,
        };
        core.append_task(&task, event)?;
        Ok(key)
    })?;
    // A proof or a check needs no answer; work given back or dropped changes what they do.
    let message = match body.status {
        ItemStatus::Todo | ItemStatus::Doing | ItemStatus::Dropped => note.as_deref(),
        ItemStatus::Done | ItemStatus::Verified => None,
    };
    item_changed(core, &task, &key, message)
}

#[derive(Deserialize)]
pub struct CommentBody {
    text: String,
}

/// `POST /tasks/{t}/documents/{name}/items/{item}/comments`.
pub async fn comment(
    State(state): State<AppState>,
    Path((task, name, id)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<CommentBody>,
) -> ApiResult<Json<ItemChanged>> {
    let core = &state.core;
    let task = task_id(task);
    let text = clean(Some(body.text))
        .ok_or_else(|| ApiError::invalid("empty_message", "the comment is empty"))?;
    let key = with_documents(core, &task, |_, state| {
        let key = key_of(state, &name, id)?;
        let event = TaskEvent::ItemCommented {
            document: key.document.clone(),
            item: key.item.clone(),
            text: text.clone(),
            by: Actor::Human,
        };
        core.append_task(&task, event)?;
        Ok(key)
    })?;
    item_changed(core, &task, &key, Some(&text))
}

/// The item of a URL, spelled as journaled.
fn key_of(state: &TaskState, name: &str, id: String) -> ApiResult<ItemKey> {
    let mut key = ItemKey {
        document: name_of(name)?,
        item: id,
    };
    key.item = item(state, &key)?.id.clone();
    Ok(key)
}

#[derive(Serialize)]
pub struct NotesView {
    topic: String,
    updated_at: Option<Timestamp>,
    text: String,
}

/// `GET /tasks/{t}/notes`: what the agents of the task wrote for each other.
pub async fn notes(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<NotesView>>> {
    let dir = state.core.task(&task_id(task))?.folder.notes();
    let mut views = Vec::new();
    for topic in notes::topics(&dir) {
        views.push(NotesView {
            text: notes::topic_text(&dir, &topic.topic).map_err(ApiError::internal)?,
            topic: topic.topic,
            updated_at: topic.updated_at,
        });
    }
    Ok(Json(views))
}
