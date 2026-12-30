//! The documents as the API shows them.

use crate::core::{Core, TaskRuntime, lock};
use crate::error::ApiResult;
use honeypot_core::projection::TaskState;
use honeypot_core::{
    Actor, DocumentKind, DocumentRecord, ExecutionId, ItemCounts, ItemEntry, ItemRecord,
    ItemStatus, TaskId,
};
use honeypot_engine::documents::item_section;
use jiff::Timestamp;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

use super::{QuestionView, as_published, document, is_live, question_views, text_of};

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
pub(super) struct Names<'a> {
    core: &'a Core,
    runs: HashMap<ExecutionId, BTreeMap<String, (String, Option<String>)>>,
}

impl<'a> Names<'a> {
    pub(super) fn new(core: &'a Core) -> Self {
        Self {
            core,
            runs: HashMap::new(),
        }
    }

    pub(super) fn view(&mut self, actor: &Actor) -> ActorView {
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
            self.core
                .read_exec(&agent.execution, |state| {
                    state
                        .agents
                        .iter()
                        .map(|(id, a)| (id.clone(), (a.name.clone(), a.label.clone())))
                        .collect()
                })
                .unwrap_or_default()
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
    pub(super) updated_at: Timestamp,
    counts: ItemCounts,
    /// How many questions nobody answered yet.
    open_questions: usize,
    /// The version the human read last. `null`: none.
    read_version: Option<u32>,
    /// The report to read first: one at most, said in the list only.
    pub(super) latest_report: bool,
    /// The files of code written after the report to read first; zero for the others.
    pub(super) changes_since: u32,
}

impl DocumentView {
    pub(super) fn new(
        names: &mut Names<'_>,
        task: &TaskId,
        name: &str,
        d: &DocumentRecord,
    ) -> Self {
        Self {
            open_questions: d.open_questions().count(),
            read_version: lock(&names.core.visit).visit().read_version(task, name),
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
            latest_report: false,
            changes_since: 0,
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
    pub(super) fn new(names: &mut Names<'_>, item: &ItemRecord, text: &str) -> Self {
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
    /// Those asked up to this version, as they stand today.
    questions: Vec<QuestionView>,
    items: Vec<ItemView>,
    /// Where the items stand today, when a version was asked for: `items` and the counts are
    /// then those of the day it was published.
    #[serde(skip_serializing_if = "Option::is_none")]
    tracking: Option<TrackingView>,
}

#[derive(Serialize)]
struct TrackingView {
    counts: ItemCounts,
    items: Vec<ItemView>,
}

pub(super) fn detail(
    core: &Core,
    task: &TaskId,
    runtime: &TaskRuntime,
    state: &TaskState,
    name: &str,
    version: Option<u32>,
) -> ApiResult<DocumentDetail> {
    let record = document(state, name)?;
    let latest = text_of(runtime, name, record.version);
    let mut names = Names::new(core);
    let Some(version) = version else {
        let text = latest?;
        return Ok(DocumentDetail {
            document: DocumentView::new(&mut names, task, name, record),
            shown_version: record.version,
            questions: question_views(&mut names, record, record.version),
            items: item_views(&mut names, record, &text),
            tracking: None,
            text,
        });
    };
    let text = text_of(runtime, name, version)?;
    let published = as_published(runtime, name, version)?;
    let mut document = DocumentView::new(&mut names, task, name, &published);
    document.version = record.version;
    document.open_questions = record.open_questions().count();
    // The text of today only gives the sections of the items: without it, they have none.
    let latest = latest.unwrap_or_default();
    Ok(DocumentDetail {
        document,
        shown_version: version,
        questions: question_views(&mut names, record, version),
        items: item_views(&mut names, &published, &text),
        tracking: Some(TrackingView {
            counts: record.counts(),
            items: item_views(&mut names, record, &latest),
        }),
        text,
    })
}

fn item_views(names: &mut Names<'_>, record: &DocumentRecord, text: &str) -> Vec<ItemView> {
    let view = |item| ItemView::new(names, item, text);
    record.items.iter().map(view).collect()
}
