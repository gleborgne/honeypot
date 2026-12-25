//! What changed during a batch: from the state of its runs and from the journal of the task.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;

use super::{BatchDocument, BatchFacts, BatchItems, MAX_LISTED};
use crate::projection::{FileCount, TASK_POINTS, TaskRecord, TestResult, Written};
use crate::{Actor, EventEnvelope, ExecutionId, ExecutionState, TaskEvent};

/// The time a batch lasted, both ends included.
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub from: Timestamp,
    pub to: Timestamp,
}

impl Span {
    fn holds(self, at: Timestamp) -> bool {
        self.from <= at && at <= self.to
    }
}

/// `runs`: the runs of the batch as they are at its end. `agents`: those that acted. `task`: what
/// the agents did in the task, with its time; `task_span`: which part of it is of this batch.
pub(super) fn facts(
    runs: &BTreeMap<ExecutionId, ExecutionState>,
    agents: &[(ExecutionId, String)],
    record: &TaskRecord,
    task: &[(Timestamp, &EventEnvelope<TaskEvent>)],
    span: Span,
    task_span: Span,
) -> BatchFacts {
    let mut seen: Vec<(&String, &Written)> = runs
        .values()
        .flat_map(|state| &state.work.written)
        .filter(|(_, w)| span.holds(w.at))
        .collect();
    seen.sort_by_key(|(_, w)| w.at);
    let written: Vec<_> = seen.iter().map(|(key, w)| (*key, w.at)).collect();
    let mut facts = BatchFacts {
        files: files(&written),
        paths: paths(&seen),
        tests: tests(runs, &written, span),
        agents: names(runs, agents),
        ..BatchFacts::default()
    };
    changes(&mut facts, runs, record, task, task_span);
    facts
}

/// The files written for sure, each once. A command may have written others: "at least".
fn files(written: &[(&String, Timestamp)]) -> Option<FileCount> {
    let at = written.iter().map(|(_, at)| *at).max()?;
    let distinct: BTreeSet<&String> = written.iter().map(|(key, _)| *key).collect();
    Some(FileCount {
        count: distinct.len() as u32,
        exact: false,
        at,
    })
}

/// Two runs may have written the same file: it is named once.
fn paths(written: &[(&String, &Written)]) -> Vec<String> {
    let mut named = BTreeSet::new();
    let once = written.iter().filter(|(key, _)| named.insert(*key));
    once.take(MAX_LISTED).map(|(_, w)| w.path.clone()).collect()
}

fn tests(
    runs: &BTreeMap<ExecutionId, ExecutionState>,
    written: &[(&String, Timestamp)],
    span: Span,
) -> Option<TestResult> {
    let seen = runs.values().flat_map(|state| &state.work.tests);
    let last = seen.filter(|t| span.holds(t.at)).max_by_key(|t| t.at)?;
    let since: BTreeSet<&String> = written
        .iter()
        .filter(|(_, at)| *at > last.at)
        .map(|(key, _)| *key)
        .collect();
    Some(TestResult {
        changes_since: since.len() as u32,
        ..last.clone()
    })
}

fn names(
    runs: &BTreeMap<ExecutionId, ExecutionState>,
    agents: &[(ExecutionId, String)],
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (run, agent) in agents {
        let Some(track) = runs.get(run).and_then(|state| state.agents.get(agent)) else {
            continue;
        };
        let name = track.label.as_ref().unwrap_or(&track.name);
        if !names.contains(name) && names.len() < MAX_LISTED {
            names.push(name.clone());
        }
    }
    names
}

/// The documents, the items and the points, as the agents of these runs left them.
fn changes(
    facts: &mut BatchFacts,
    runs: &BTreeMap<ExecutionId, ExecutionState>,
    record: &TaskRecord,
    task: &[(Timestamp, &EventEnvelope<TaskEvent>)],
    span: Span,
) {
    let ours = |by: &Actor| matches!(by, Actor::Agent(a) if runs.contains_key(&a.execution));
    let mut documents: BTreeMap<&str, BatchDocument> = BTreeMap::new();
    // Whether the last word of the agents about the item is that it is closed.
    let mut closed: BTreeMap<(&str, &str), bool> = BTreeMap::new();
    for (_, envelope) in task.iter().filter(|(at, _)| span.holds(*at)) {
        match &envelope.event {
            TaskEvent::DocumentPublished {
                document,
                kind,
                title,
                version,
                by,
                ..
            } if ours(by) => {
                documents.insert(
                    document,
                    BatchDocument {
                        name: document.clone(),
                        version: *version,
                        kind: *kind,
                        title: title.clone(),
                    },
                );
            }
            TaskEvent::ItemUpdated {
                document,
                item,
                status,
                by,
                ..
            } if ours(by) => {
                closed.insert((document, item), status.is_handled());
            }
            _ => {}
        }
    }
    facts.documents = documents.into_values().take(MAX_LISTED).collect();
    let mut items: BTreeMap<&str, u32> = BTreeMap::new();
    let mut points = BTreeSet::new();
    for ((document, item), _) in closed.into_iter().filter(|(_, closed)| *closed) {
        if document != TASK_POINTS {
            *items.entry(document).or_default() += 1;
            continue;
        }
        let id = item.parse().ok().and_then(|id| record.point(id));
        points.extend(id.map(|p| p.number));
    }
    facts.points = points.into_iter().collect();
    facts.items = items
        .into_iter()
        .take(MAX_LISTED)
        .map(|(document, count)| BatchItems {
            document: document.to_owned(),
            count,
        })
        .collect();
}
