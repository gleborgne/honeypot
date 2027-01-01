//! Who may rewrite a document or change an item, and the refusals.

use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use honeypot_core::projection::{TASK_POINTS, TaskPoint, TaskState};
use honeypot_core::{Actor, AgentRef, DocumentRecord, ItemRecord, ItemSpec, ItemStatus, TaskId};
use honeypot_engine::documents::{MAX_DOCUMENT_BYTES, document_name};
use honeypot_engine::{DocumentCaller, ItemKey, NewDocument};
use std::collections::BTreeSet;

use super::{same_text, same_tries, still_open};

/// Most files, and most other items, one item of a plan names.
const MAX_PLANNED: usize = 200;
/// Longest planned file, in characters.
const MAX_PATH_CHARS: usize = 1000;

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
pub(super) fn line_of(core: &Core, task: &TaskId, agent: &AgentRef) -> Vec<AgentRef> {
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

pub(super) fn is_live(core: &Core, agent: &AgentRef) -> bool {
    core.engine
        .agents(&agent.execution)
        .iter()
        .any(|a| a.id.as_str() == agent.agent && a.status.is_live())
}

/// While `owner` is alive, only itself and the agents above it decide about its work.
pub(super) fn may_decide(core: &Core, by: &DocumentCaller, owner: &AgentRef) -> bool {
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

pub(super) fn document<'a>(state: &'a TaskState, name: &str) -> ApiResult<&'a DocumentRecord> {
    state
        .documents
        .get(name)
        .ok_or_else(|| unknown_document(state, name))
}

/// `points`: those the caller may see.
pub(super) fn item<'a>(
    state: &'a TaskState,
    key: &ItemKey,
    points: &[&'a TaskPoint],
) -> ApiResult<&'a ItemRecord> {
    let items: Vec<&ItemRecord> = match key.document == TASK_POINTS {
        true => points.iter().map(|p| &p.item).collect(),
        false => document(state, &key.document)?.items.iter().collect(),
    };
    let known = || {
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        ids.join(", ")
    };
    items
        .iter()
        .copied()
        .find(|i| i.is(&key.item))
        .ok_or_else(|| {
            ApiError::not_found(
                "unknown_item",
                format!("no item {key} (its items: {})", known()),
            )
        })
}

pub(super) fn name_of(raw: &str) -> ApiResult<String> {
    document_name(raw).map_err(|e| ApiError::invalid("invalid_document", e.message))
}

pub(super) fn check_content(new: &NewDocument) -> ApiResult<()> {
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
        if item.files.len() > MAX_PLANNED || item.waits_for.len() > MAX_PLANNED {
            return Err(ApiError::invalid(
                "invalid_document",
                format!("the item {id} names more than {MAX_PLANNED} files or items it waits for"),
            ));
        }
        if item
            .files
            .iter()
            .any(|f| f.chars().count() > MAX_PATH_CHARS)
        {
            return Err(ApiError::invalid(
                "invalid_document",
                format!("a file of the item {id} is longer than {MAX_PATH_CHARS} characters"),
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
pub(super) fn normalized(items: Vec<ItemSpec>, current: Option<&DocumentRecord>) -> Vec<ItemSpec> {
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
            waits_for: said(spec.waits_for),
            files: said(spec.files),
        })
        .collect()
}

/// Each one once, without what is empty.
fn said(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in words {
        let word = word.trim();
        if !word.is_empty() && !out.iter().any(|w| w == word) {
            out.push(word.to_owned());
        }
    }
    out
}

/// Nothing to journal: the same document is published again.
pub(super) fn is_same(record: &DocumentRecord, new: &NewDocument, text: &str) -> bool {
    record.kind == new.kind
        && record.title == new.title
        && record.summary == new.summary
        && new.items.iter().all(|spec| {
            record.item(&spec.id).is_some_and(|i| {
                i.title == spec.title
                    && (spec.severity.is_none() || i.severity == spec.severity)
                    && (!spec.plans_something()
                        || (&i.waits_for, &i.files) == (&spec.waits_for, &spec.files))
            })
        })
        && (new.questions.as_ref()).is_none_or(|asked| *asked == still_open(record))
        && (new.tries.as_ref()).is_none_or(|asked| same_tries(record, asked))
        && same_text(text, &new.text)
}

pub(super) fn refused(message: impl Into<String>) -> ApiError {
    ApiError::conflict("document_refused", message)
}

pub(super) fn stale(record: &DocumentRecord, message: String) -> ApiError {
    ApiError::conflict("document_changed", message).with("current_version", record.version)
}

/// What an agent may not do to an existing text.
pub(super) fn check_rewrite(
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
                "the user wrote version {version} of `{name}`: read it, keep what they changed, \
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
pub(super) fn check_status(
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
                "you did `{key}`: another agent or the user has to verify it"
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

pub(super) fn clean(note: Option<String>) -> Option<String> {
    note.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
}
