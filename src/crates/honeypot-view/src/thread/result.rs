//! The result of a run, at three depths: two lines in a list, the task, the review (and the phone).

use honeypot_client::TaskResult;
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::{ResultDocument, ResultFacts, WorkKind};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::logbook::{BatchFact, Opens};
use super::page::listed;
use super::{author_name, one_line};
use crate::board::{at_words, files_text, full_stop, quoted, tests_standing};
use crate::documents::stale_words;
use crate::viewmodel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Depth {
    /// A title and one line.
    TwoLines,
    /// The page of the task.
    Task,
    /// Everything: before a review, and on the phone.
    Review,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The title of the document, else how the run ended.
    pub title: String,
    /// What it says, or where it failed.
    pub text: Option<String>,
    /// Who says it: "Dev, version 3, at 10:20".
    pub author: Option<String>,
    /// What to look at first for this kind of work, first.
    pub facts: Vec<BatchFact>,
    pub failed: Option<Failed>,
    /// "The code changed 3 times since".
    pub stale: Option<String>,
    /// "2 to decide".
    pub questions: Option<String>,
    /// "Written and not published: notes.md".
    pub orphans: Option<String>,
    /// The document to open.
    pub opens: Option<Opens>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// "Step “Tests”".
    pub step: Option<String>,
    pub reason: Option<String>,
    /// "The code from before is kept: you can go back to it."
    pub checkpoint: Option<String>,
}

impl Report {
    /// The two lines of a list: the title, then the text, or the facts for want of one.
    pub fn two_lines(&self) -> (String, Option<String>) {
        let facts: Vec<&str> = self.facts.iter().map(|fact| fact.text.as_str()).collect();
        let facts = (!facts.is_empty()).then(|| facts.join(" · "));
        (self.title.clone(), self.text.clone().or(facts))
    }
}

/// `None`: nothing was produced yet.
pub fn report(result: &TaskResult, depth: Depth, now: Timestamp) -> Option<Report> {
    let facts = &result.facts;
    let document = facts.document.as_ref();
    let failed = facts.failure.as_ref().map(|failure| {
        let words = |text: &Option<String>| {
            let text = text.as_deref().map(one_line);
            text.filter(|text| !text.is_empty())
        };
        Failed {
            step: words(&failure.step).map(|name| trf("ui.board.say.step", &[("name", name)])),
            // The one of an interruption is for developers, in English.
            reason: words(&failure.reason)
                .filter(|_| facts.status != Some(ExecutionStatus::Interrupted))
                .map(|reason| full_stop(&reason)),
            checkpoint: failure.checkpoint.then(|| tr("ui.result.checkpoint")),
        }
    });
    let (text, author) = match (&failed, document) {
        (Some(failed), _) => (failure_line(failed), None),
        (None, Some(document)) => (summary(document), Some(signed(result, document, now))),
        (None, None) => quote(facts, now),
    };
    let known = report_facts(facts, depth);
    if text.is_none() && known.is_empty() && document.is_none() && failed.is_none() {
        return None;
    }
    let questions = facts.questions.open;
    let deeper = depth >= Depth::Task;
    let review = depth == Depth::Review;
    Some(Report {
        title: title(facts, failed.is_some()),
        text,
        author: author.filter(|_| deeper),
        facts: known,
        failed: failed.filter(|_| deeper),
        stale: facts.stale.filter(|_| deeper).and_then(stale_words),
        questions: (deeper && questions > 0).then(|| trn("ui.glance.to_decide", questions)),
        orphans: (review && !facts.orphans.is_empty())
            .then(|| trf("ui.result.orphans", &[("files", listed(&facts.orphans))])),
        opens: document.map(|document| Opens::Document {
            name: document.name.clone(),
            version: document.version,
        }),
    })
}

fn title(facts: &ResultFacts, failed: bool) -> String {
    let status = |status| tr(viewmodel::status_label_key(status));
    if failed {
        return status(facts.status.unwrap_or(ExecutionStatus::Failed));
    }
    let document = facts.document.as_ref().map(|d| d.title.trim());
    match (document.filter(|t| !t.is_empty()), facts.status) {
        (Some(title), _) => title.to_owned(),
        (None, Some(known)) => status(known),
        (None, None) => tr("ui.thread.recap"),
    }
}

fn failure_line(failed: &Failed) -> Option<String> {
    match (&failed.step, &failed.reason) {
        (Some(step), Some(reason)) => Some(trf(
            "ui.result.failed_at",
            &[("step", step.clone()), ("reason", reason.clone())],
        )),
        (step, reason) => step.as_ref().map(|s| full_stop(s)).or(reason.clone()),
    }
}

fn summary(document: &ResultDocument) -> Option<String> {
    let summary = document.summary.trim();
    (!summary.is_empty()).then(|| summary.to_owned())
}

fn signed(result: &TaskResult, document: &ResultDocument, now: Timestamp) -> String {
    let when = at_words(document.at, now);
    let version = ("version", document.version.to_string());
    match result.author.as_ref().map(author_name) {
        Some(who) => trf(
            "ui.document.signed",
            &[("who", who), version, ("when", when)],
        ),
        None => trf("ui.document.dated", &[version, ("when", when)]),
    }
}

fn quote(facts: &ResultFacts, now: Timestamp) -> (Option<String>, Option<String>) {
    let said = facts.said.as_ref().filter(|s| !s.text.trim().is_empty());
    let text = said.map(|said| {
        let text = said.text.trim().to_owned();
        trf("ui.glance.quote", &[("text", text)])
    });
    (text, said.map(|said| quoted(said, false, now).words))
}

fn report_facts(facts: &ResultFacts, depth: Depth) -> Vec<BatchFact> {
    let files = files_text(facts.files.as_ref()).map(|text| {
        let some = facts.files.is_some_and(|files| files.count > 0);
        BatchFact::new(text, some.then_some(Opens::TaskFiles))
    });
    let tests = facts.tests.as_ref();
    let tests =
        tests.map(|tests| BatchFact::tests(tests_standing(tests, facts.files), tests.passed));
    let point = |key: &str, count: u32| {
        let open = Opens::Points(Vec::new());
        (count > 0).then(|| BatchFact::new(trn(key, count), Some(open)))
    };
    let points = &facts.points;
    let to_check = point("ui.glance.points.to_check", points.to_check);
    let todo = point("ui.glance.points.todo", points.todo);
    // Of a text, the changes of the code and the tests are not what matters.
    let of_text = matches!(
        facts.work,
        Some(WorkKind::Audit | WorkKind::Plan | WorkKind::Analysis)
    );
    let ordered = match (of_text, depth) {
        (true, Depth::Review) => [todo, to_check, files, tests],
        (true, _) => [todo, to_check, None, None],
        (false, Depth::TwoLines) => [files, tests, None, None],
        (false, _) => [files, tests, to_check, todo],
    };
    ordered.into_iter().flatten().collect()
}
