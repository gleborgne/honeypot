//! The [`DocumentHost`] given to the engine: what agents do with documents.

use crate::api::points::{marks as point_marks, note_received, settle, state_of};
use crate::api::runs::api_to_tool;
use crate::core::{Core, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};
use honeypot_core::projection::{PointState, TASK_POINTS, TaskPoint, TaskRecord, TaskState};
use honeypot_core::{Actor, AgentRef, DocumentRecord, ItemRecord, ItemStatus, TaskEvent, TaskId};
use honeypot_engine::documents::{StoredDocument, excerpt};
use honeypot_engine::tools::ToolError;
use honeypot_engine::{
    DocumentBrief, DocumentCaller, DocumentHost, ItemKey, NewDocument, Published,
};
use jiff::Timestamp;
use std::sync::{Arc, Weak};

use super::{
    adopt_edits, check_content, check_rewrite, check_status, checked_questions, checked_tries,
    clean, document, is_same, item, known_to_ask, may_decide, name_of, normalized, refused,
    store_version, text_of,
};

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

pub(super) fn with_documents<T>(
    core: &Core,
    task: &TaskId,
    f: impl FnOnce(&TaskRuntime, &TaskState) -> ApiResult<T>,
) -> ApiResult<T> {
    let runtime = core.task(task)?;
    let _guard = lock(&runtime.documents);
    // An agent may read a message and answer its points before anything else heard of it.
    note_received(core, task, &runtime)?;
    let state = adopt_edits(core, task, &runtime)?;
    f(&runtime, &state)
}

/// Nobody will do what an agent had left of the plans: the human decided it at `at`, `note` says
/// why. An item somebody changed since stays as it is, so that it can be done again.
pub(crate) fn drop_items_of(
    core: &Core,
    task: &TaskId,
    agent: &AgentRef,
    at: Timestamp,
    note: &str,
) -> ApiResult<()> {
    with_documents(core, task, |_, state| {
        for (document, record) in &state.documents {
            let left = |item: &&ItemRecord| {
                let its = item.agent.as_ref() == Some(agent) && !item.status.is_handled();
                its && item.updated_at <= at
            };
            for item in record.items.iter().filter(left) {
                let event = TaskEvent::ItemUpdated {
                    document: document.clone(),
                    item: item.id.clone(),
                    status: ItemStatus::Dropped,
                    by: Actor::Human,
                    note: Some(note.to_owned()),
                    agent: None,
                };
                core.append_task(task, event)?;
            }
        }
        Ok(())
    })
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
            None => serde_json::to_value(briefs(state, &all_points(state), &[])),
            Some(name) => {
                let name = name_of(name)?;
                let document = current(runtime, state, &name, &all_points(state), &[])?;
                let item = item.map(|id| document.record.item_id(id));
                let found = excerpt(name, &document, section, item)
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

/// The title of a document, and its text at the two versions.
pub(crate) fn versions(
    core: &Core,
    task: &TaskId,
    name: &str,
    (from, to): (u32, u32),
) -> ApiResult<(String, String, String)> {
    with_documents(core, task, |runtime, state| {
        let name = name_of(name)?;
        let title = document(state, &name)?.title.clone();
        let text = |version| text_of(runtime, &name, version);
        Ok((title, text(from)?, text(to)?))
    })
}

fn all_points(state: &TaskState) -> Vec<&TaskPoint> {
    state.record.iter().flat_map(|task| &task.points).collect()
}

/// The points the run of `by` was given. It knows nothing of the others.
fn points_of<'a>(state: &'a TaskState, by: &DocumentCaller) -> Vec<&'a TaskPoint> {
    let record = state.record.as_ref();
    record.map_or_else(Vec::new, |r| r.entrusted_to(&by.agent.execution))
}

fn unsent<'a>(core: &Core, state: &'a TaskState) -> Vec<&'a TaskPoint> {
    all_points(state)
        .into_iter()
        .filter(|point| state_of(core, point) == PointState::Available)
        .collect()
}

fn unsent_summary(count: usize) -> String {
    format!("{count} point(s) have not been sent by the user.")
}

fn with_unsent(
    document: Option<(DocumentRecord, String)>,
    drafts: &[&TaskPoint],
) -> Option<(DocumentRecord, String)> {
    if drafts.is_empty() {
        return document;
    }
    let (mut record, mut text) = match document {
        Some(document) => document,
        None => {
            let (mut record, _) = TaskRecord::points_document(drafts.first().copied())?;
            record.items.clear();
            (record, String::new())
        }
    };
    record.summary = unsent_summary(drafts.len());
    text.insert_str(
        0,
        &format!(
            "{} Do not work on them unless the user explicitly asks you in \
         the conversation to take them. When asked, use `update_items` with `doing` and a note \
         citing the user's request to take each requested point, then read the document again.\n\n",
            record.summary
        ),
    );
    text.push_str("\n\n# Points not sent\n");
    for point in drafts {
        text.push_str(&format!(
            "\n- `{TASK_POINTS}#{}` (point {}, not sent): {}",
            point.id, point.number, point.item.title
        ));
    }
    Some((record, text))
}

/// A document as it is now, with its text. The points of the human read like one.
fn current(
    runtime: &TaskRuntime,
    state: &TaskState,
    name: &str,
    points: &[&TaskPoint],
    drafts: &[&TaskPoint],
) -> ApiResult<StoredDocument> {
    if name == TASK_POINTS
        && let Some((record, text)) =
            with_unsent(TaskRecord::points_document(points.iter().copied()), drafts)
    {
        // What the human wrote may hold any heading: a point is found by its number.
        let texts = points.iter().map(|p| (p.item.id.clone(), p.for_agent()));
        return Ok(StoredDocument {
            record,
            text,
            item_texts: Some(texts.collect()),
        });
    }
    let record = document(state, name)?;
    Ok(StoredDocument {
        text: text_of(runtime, name, record.version)?,
        record: record.clone(),
        item_texts: None,
    })
}

fn briefs(state: &TaskState, points: &[&TaskPoint], drafts: &[&TaskPoint]) -> Vec<DocumentBrief> {
    let brief = |name: &str, d: &DocumentRecord| DocumentBrief {
        name: name.to_owned(),
        kind: d.kind,
        title: d.title.clone(),
        summary: d.summary.clone(),
        version: d.version,
        items: d.counts(),
    };
    let points = with_unsent(TaskRecord::points_document(points.iter().copied()), drafts);
    let points = points.map(|(d, _)| brief(TASK_POINTS, &d));
    let documents = state.documents.iter().map(|(name, d)| brief(name, d));
    points.into_iter().chain(documents).collect()
}

impl DocumentHost for Host {
    fn list(&self, by: &DocumentCaller) -> Vec<DocumentBrief> {
        self.with(&by.task, |core, _, state| {
            Ok(briefs(state, &points_of(state, by), &unsent(core, state)))
        })
        .unwrap_or_default()
    }

    fn read(&self, by: &DocumentCaller, name: &str) -> Result<StoredDocument, ToolError> {
        self.with(&by.task, |core, runtime, state| {
            current(
                runtime,
                state,
                &name_of(name)?,
                &points_of(state, by),
                &unsent(core, state),
            )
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
        self.with(&by.task, |core, runtime, state| {
            let note = clean(note);
            let points = points_of(state, by);
            let found = item(state, key, &points);
            if found.is_err() && key.document == TASK_POINTS && status == ItemStatus::Doing {
                return take_unsent(core, runtime, by, key, note);
            }
            let found = found?;
            let agent = check_status(core, by, key, found, status, note.as_deref())?;
            let event = TaskEvent::ItemUpdated {
                document: key.document.clone(),
                item: found.id.clone(),
                status,
                by: Actor::Agent(by.agent.clone()),
                note,
                agent,
            };
            core.append_task(&by.task, event)?;
            if key.document == TASK_POINTS {
                point_marks::moved(core, &by.task, &found.id, status);
            }
            Ok(())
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
                let point = (key.document == TASK_POINTS).then(|| item.clone());
                let event = TaskEvent::ItemUpdated {
                    document: key.document.clone(),
                    item,
                    status: ItemStatus::Doing,
                    by: Actor::Agent(by.agent.clone()),
                    note: None,
                    agent: Some(to.clone()),
                };
                core.append_task(&by.task, event)?;
                if let Some(point) = point {
                    point_marks::moved(core, &by.task, &point, ItemStatus::Doing);
                }
            }
            Ok(())
        })
    }

    fn unfinished(&self, agent: &DocumentCaller) -> Vec<(ItemKey, String)> {
        self.with(&agent.task, |_, _, state| {
            let mut out = Vec::new();
            let points = all_points(state).into_iter();
            let points = points.map(|point| (TASK_POINTS, std::slice::from_ref(&point.item)));
            let documents = state
                .documents
                .iter()
                .map(|(n, record)| (n.as_str(), record.items.as_slice()));
            for (name, items) in points.chain(documents) {
                for item in items {
                    if item.status == ItemStatus::Doing && item.agent.as_ref() == Some(&agent.agent)
                    {
                        let key = ItemKey {
                            document: name.to_owned(),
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

fn take_unsent(
    core: &Core,
    runtime: &TaskRuntime,
    by: &DocumentCaller,
    key: &ItemKey,
    note: Option<String>,
) -> ApiResult<()> {
    let note = note.ok_or_else(|| {
        refused("cite the user's explicit request to take this unsent point in `note`")
    })?;
    // The documents are already locked. Avoid waiting on a command that might need them.
    let _gate = runtime
        .gate
        .try_lock()
        .map_err(|_| crate::api::points::stale())?;
    settle(core, &by.task)?;
    let state = runtime.state();
    let point = state
        .record
        .as_ref()
        .and_then(|record| record.points.iter().find(|p| p.item.is(&key.item)))
        .filter(|p| state_of(core, p) == PointState::Available)
        .ok_or_else(|| refused(format!("`{key}` is no longer available to take")))?;
    let status = ItemStatus::Doing;
    let agent = check_status(core, by, key, &point.item, status, Some(&note))?;
    core.append_task(
        &by.task,
        TaskEvent::ItemUpdated {
            document: key.document.clone(),
            item: point.item.id.clone(),
            status,
            by: Actor::Agent(by.agent.clone()),
            note: Some(note),
            agent,
        },
    )?;
    point_marks::moved(core, &by.task, &point.item.id, status);
    Ok(())
}

fn check_assign<'a>(
    core: &Core,
    by: &DocumentCaller,
    state: &'a TaskState,
    key: &ItemKey,
) -> ApiResult<&'a ItemRecord> {
    let found = item(state, key, &points_of(state, by))?;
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

pub(super) fn publish_for_agent(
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
    if new.name == TASK_POINTS {
        return Err(refused(format!(
            "`{TASK_POINTS}` holds the points of the user: follow them with `update_items`, and \
             publish your document under another name"
        )));
    }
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
    new.questions = match new.questions {
        Some(asked) => {
            let asked = known_to_ask(&runtime.folder, asked, current)?;
            Some(checked_questions(asked, current)?)
        }
        None => None,
    };
    new.tries = new.tries.map(checked_tries).transpose()?;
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
