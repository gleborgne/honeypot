//! What a run produced: its document, and the facts HoneyPot counted around it.
//!
//! [`result_for`] is the only place that picks a document. It never falls back on the document of
//! another run: two variants of one task are two results, and the last one written is not "the"
//! result.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::TestResult;
use super::task_glance::{count_points, live_in, newest_tests, written};
use super::{ExecutionState, FileCount, PointCount, RunGlance, Said, TaskRecord, TaskState};
use crate::document::VersionRecord;
use crate::orphans::is_markdown;
use crate::{Actor, DocumentKind, DocumentRecord, ExecutionId, ExecutionStatus, StepState, TaskId};

/// What is looked at: a task, one of its runs, one version of its document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultTarget {
    pub task: TaskId,
    /// `None`: the run that says where the task stands.
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    /// `None`: the last version this run made.
    #[serde(default)]
    pub version: Option<u32>,
}

/// What kind of work it was: it says what the screens show first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    /// Where it blocks, and what can be taken back.
    Failure,
    Audit,
    Plan,
    /// The pictures, before and after.
    Screen,
    /// A document and no change of the code.
    Analysis,
    /// The files, the tests, the points.
    Correction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultDocument {
    pub name: String,
    pub version: u32,
    /// The last version of the document, whoever wrote it.
    pub last_version: u32,
    pub kind: DocumentKind,
    pub title: String,
    pub summary: String,
    pub at: Timestamp,
    pub by: Actor,
    pub execution: Option<ExecutionId>,
    /// The code the author had before its eyes.
    pub code: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionCount {
    pub open: u32,
    pub answered: u32,
}

/// Where a run stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultFailure {
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    /// HoneyPot kept a state of the code to go back to.
    pub checkpoint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultFacts {
    /// With the run it was resolved to.
    pub target: ResultTarget,
    pub work: Option<WorkKind>,
    pub status: Option<ExecutionStatus>,
    pub document: Option<ResultDocument>,
    /// The last sentence of an agent: what is left to show without any document.
    pub said: Option<Said>,
    pub files: Option<FileCount>,
    /// `changes_since`: the files written after them.
    pub tests: Option<TestResult>,
    /// All those of the task.
    pub points: PointCount,
    /// Those of the documents of this run.
    pub questions: QuestionCount,
    /// How many files of code were written for sure after the document. `None` without one.
    pub stale: Option<u32>,
    pub failure: Option<ResultFailure>,
    /// Markdown files written and never published. Filled by the service.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orphans: Vec<String>,
}

/// One run of the task, read once.
#[derive(Debug, Clone)]
pub struct RunResult {
    glance: RunGlance,
    status: ExecutionStatus,
    chiefs: BTreeSet<String>,
    /// The files that are not Markdown: their place, and when.
    code: Vec<(String, Timestamp)>,
    failure: Option<ResultFailure>,
}

/// The files that are not Markdown a run wrote for sure: their place, and when.
pub fn code_written(state: &ExecutionState) -> impl Iterator<Item = (&String, Timestamp)> {
    let written = state.work.written.iter();
    let code = written.filter(|(_, written)| !is_markdown(&written.path));
    code.map(|(place, written)| (place, written.at))
}

impl RunResult {
    pub fn of(execution: &ExecutionId, state: &ExecutionState) -> Self {
        let chiefs = state.agents.iter().filter(|(_, a)| a.parent.is_none());
        let blocked = matches!(
            state.lifecycle,
            ExecutionStatus::Failed | ExecutionStatus::Interrupted
        );
        let failed_step = || {
            let mut steps = state.steps.iter();
            steps
                .find(|(_, s)| s.state == StepState::Failed)
                .map(|(id, _)| id.to_string())
        };
        Self {
            glance: RunGlance::of(execution, state),
            status: state.lifecycle,
            chiefs: chiefs.map(|(id, _)| id.clone()).collect(),
            code: (code_written(state))
                .map(|(place, at)| (place.clone(), at))
                .collect(),
            failure: blocked.then(|| ResultFailure {
                step: failed_step(),
                reason: state.status_reason.clone(),
                checkpoint: !state.checkpoints.is_empty(),
            }),
        }
    }

    fn execution(&self) -> &ExecutionId {
        self.glance.execution()
    }
}

/// The document that is the result of the run `target` names: what its agents in charge wrote
/// for the human first, then its other documents, then those of the runs it started. A version
/// asked for must be one of that run. Without a run, the task never worked: the documents of
/// nobody.
pub fn result_for(
    state: &TaskState,
    target: &ResultTarget,
    runs: &[RunResult],
) -> Option<ResultDocument> {
    let Some(execution) = &target.execution else {
        return pick(state, None, target.version, runs);
    };
    pick(state, Some(execution), target.version, runs).or_else(|| {
        let below = state.record.as_ref()?.runs_below(execution);
        let mut found = below.iter().rev();
        found.find_map(|run| pick(state, Some(&run.execution), target.version, runs))
    })
}

fn pick(
    state: &TaskState,
    execution: Option<&ExecutionId>,
    version: Option<u32>,
    runs: &[RunResult],
) -> Option<ResultDocument> {
    let best = state
        .documents
        .iter()
        .filter_map(|(name, record)| {
            let mut made = made_by(record, execution);
            Some((name, record, made.next_back()?))
        })
        .max_by_key(|(_, _, last)| (rank(last, runs), last.at));
    let (name, record, last) = best?;
    let shown = match version {
        Some(version) => made_by(record, execution).find(|v| v.version == version)?,
        None => last,
    };
    Some(ResultDocument {
        name: name.clone(),
        version: shown.version,
        last_version: record.version,
        kind: shown.kind,
        title: shown.title.clone(),
        summary: shown.summary.clone(),
        at: shown.at,
        by: shown.by.clone(),
        execution: shown.execution.clone(),
        code: shown.code.clone(),
    })
}

fn made_by<'a>(
    record: &'a DocumentRecord,
    execution: Option<&'a ExecutionId>,
) -> impl DoubleEndedIterator<Item = &'a VersionRecord> {
    let versions = record.versions.iter();
    versions.filter(move |v| v.execution.as_ref() == execution)
}

/// How much a document looks like the conclusion of its run.
fn rank(version: &VersionRecord, runs: &[RunResult]) -> u8 {
    let in_charge = match version.by.agent() {
        // The human corrected it: they hold to it.
        None => true,
        Some(by) => runs
            .iter()
            .any(|r| *r.execution() == by.execution && r.chiefs.contains(&by.agent)),
    };
    match (version.kind, in_charge) {
        (DocumentKind::Report, true) => 5,
        (DocumentKind::Audit, true) => 4,
        (DocumentKind::Report, false) => 3,
        (DocumentKind::Audit, false) => 2,
        (DocumentKind::Plan, _) => 1,
        (DocumentKind::Other, _) => 0,
    }
}

impl ResultFacts {
    /// `leading`: the run that says where the task stands, taken when `target` names none.
    /// `files`: the count of Git for this target, when there is one. `pictures`: whether the
    /// text of a document shows images.
    pub fn of(
        state: &TaskState,
        target: ResultTarget,
        runs: &[RunResult],
        leading: Option<&ExecutionId>,
        files: Option<FileCount>,
        pictures: impl FnOnce(&ResultDocument) -> bool,
    ) -> Self {
        let target = ResultTarget {
            execution: target.execution.or_else(|| leading.cloned()),
            ..target
        };
        let document = result_for(state, &target, runs);
        let record = state.record.as_ref();
        let family = family(record, target.execution.as_ref());
        let of_family = |run: &&RunResult| family.contains(run.execution());
        let glances: Vec<&RunGlance> = (runs.iter().filter(of_family)).map(|r| &r.glance).collect();
        let run = runs
            .iter()
            .find(|r| Some(r.execution()) == target.execution.as_ref());
        let files = files.or_else(|| written(glances.iter().copied()));
        let failure = run.and_then(|r| r.failure.clone());
        let changed = runs.iter().filter(of_family).any(|r| !r.code.is_empty())
            || files.is_some_and(|f| f.exact && f.count > 0);
        let work = work(
            failure.is_some(),
            document.as_ref(),
            changed,
            document.as_ref().is_some_and(pictures),
        );
        Self {
            work,
            status: run.map(|r| r.status),
            said: (glances.iter())
                .filter_map(|g| g.said())
                .max_by_key(|said| said.at)
                .cloned(),
            tests: newest_tests(glances.iter().copied()),
            files,
            points: record
                .map(|r| count_points(&r.points, |id| live_in(runs.iter().map(|r| &r.glance), id)))
                .unwrap_or_default(),
            questions: questions(&state.documents, &family, target.execution.is_none()),
            stale: document
                .as_ref()
                .map(|d| stale(record, runs, &family, d.at)),
            failure,
            document,
            target,
            orphans: Vec::new(),
        }
    }
}

/// A run and those below it.
pub(super) fn family(
    record: Option<&TaskRecord>,
    execution: Option<&ExecutionId>,
) -> BTreeSet<ExecutionId> {
    let Some(execution) = execution else {
        return BTreeSet::new();
    };
    let below = record.map(|r| r.runs_below(execution)).unwrap_or_default();
    let below = below.into_iter().map(|r| r.execution.clone());
    below.chain([execution.clone()]).collect()
}

fn work(
    failed: bool,
    document: Option<&ResultDocument>,
    changed: bool,
    pictures: bool,
) -> Option<WorkKind> {
    if failed {
        return Some(WorkKind::Failure);
    }
    match document.map(|d| d.kind) {
        Some(DocumentKind::Audit) => Some(WorkKind::Audit),
        // A plan somebody carried out is a correction.
        Some(DocumentKind::Plan) if !changed => Some(WorkKind::Plan),
        Some(_) if pictures => Some(WorkKind::Screen),
        _ if changed => Some(WorkKind::Correction),
        Some(_) => Some(WorkKind::Analysis),
        None => None,
    }
}

fn questions(
    documents: &BTreeMap<String, DocumentRecord>,
    family: &BTreeSet<ExecutionId>,
    all: bool,
) -> QuestionCount {
    let mut count = QuestionCount::default();
    for record in documents.values() {
        for question in &record.questions {
            let run = question.execution.as_ref();
            if all || run.is_some_and(|run| family.contains(run)) {
                *match question.needs_answer() {
                    true => &mut count.open,
                    false => &mut count.answered,
                } += 1;
            }
        }
    }
    count
}

/// The files of code written after `since`, each once: by the run itself, and by those that came
/// after it. A variant that worked at the same time changed its own copy of the code.
fn stale(
    record: Option<&TaskRecord>,
    runs: &[RunResult],
    family: &BTreeSet<ExecutionId>,
    since: Timestamp,
) -> u32 {
    let counted = runs_since(record, family.clone(), since);
    let files: BTreeSet<&String> = runs
        .iter()
        .filter(|r| counted.contains(r.execution()))
        .flat_map(|r| &r.code)
        .filter(|(_, at)| *at > since)
        .map(|(place, _)| place)
        .collect();
    files.len() as u32
}

/// `family`, and the runs the human started after `since`, with those below them.
pub(super) fn runs_since(
    record: Option<&TaskRecord>,
    family: BTreeSet<ExecutionId>,
    since: Timestamp,
) -> BTreeSet<ExecutionId> {
    let mut counted = family;
    if let Some(record) = record {
        let later = record
            .executions
            .iter()
            .filter(|e| e.origin.is_none() && e.created_at > since);
        for run in later {
            counted.extend(self::family(Some(record), Some(&run.execution)));
        }
    }
    counted
}

#[cfg(test)]
mod tests;
