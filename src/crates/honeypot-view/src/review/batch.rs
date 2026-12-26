//! The report of the last batch, over the requests: the text of the logbook, its facts, and what
//! the reviewing agent thought of the whole work.

use honeypot_client::{VerdictKind, VerdictView};
use honeypot_core::projection::BatchEntry;
use honeypot_i18n::{tr, trf};

use super::Review;
use crate::board::{files_text, quoted, span_words, tests_standing};
use crate::thread::{BatchFact, CardRow, Opens, Part, RowLine, batch_facts, card_row, written_by};

#[derive(Debug, Clone, PartialEq)]
pub struct BatchBlock {
    /// "Report of batch 4".
    pub title: String,
    /// "28 min".
    pub took: String,
    /// What was done, one line each; else the words of the agent, between quotes.
    pub text: Vec<String>,
    /// "Written by the concierge".
    pub author: String,
    /// "Left" and "To decide", when the report has some.
    pub rows: Vec<CardRow>,
    /// "9 files", "214 tests passed, after the last change", the documents.
    pub facts: Vec<BatchFact>,
    pub reviewer: Option<ReviewerWords>,
}

/// What the reviewing agent says of the whole work: never the opinion of the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerWords {
    /// "Reader: no serious fault."
    pub text: String,
    pub good: bool,
    /// "Read its opinion".
    pub open: String,
}

pub(super) fn batch(review: &Review<'_>) -> Option<BatchBlock> {
    let entry = review.guide.batch.as_ref()?;
    let (text, author) = words(review, entry);
    let note = entry.note.as_ref().map(|record| &record.note);
    let plain = |lines: &[String]| lines.iter().map(|line| RowLine::plain(line)).collect();
    let rows = note.into_iter().flat_map(|note| {
        [
            card_row(Part::Left, "ui.logbook.part.left", plain(&note.left)),
            card_row(Part::Decide, "ui.logbook.part.decide", plain(&note.decide)),
        ]
    });
    Some(BatchBlock {
        title: trf("ui.guided.batch", &[("number", entry.number.to_string())]),
        took: span_words(entry.started_at, entry.ended_at)
            .unwrap_or_else(|| tr("ui.logbook.brief")),
        text,
        author,
        rows: rows.flatten().collect(),
        facts: facts(review, entry),
        reviewer: crate::agent_review::in_guided_review(review.task, review.guide.request.as_ref())
            .or_else(|| review.verdict.map(reviewer)),
    })
}

fn words(review: &Review<'_>, entry: &BatchEntry) -> (Vec<String>, String) {
    let done = entry.note.as_ref().map(|record| {
        let lines = record.note.done.iter().map(|line| line.trim().to_owned());
        let lines: Vec<String> = lines.filter(|line| !line.is_empty()).collect();
        (lines, written_by(&record.by, record.at, review.now))
    });
    let said = || {
        let said = entry.last_words.as_ref();
        let said = said.filter(|said| !said.text.trim().is_empty())?;
        let text = trf("ui.glance.quote", &[("text", said.text.trim().to_owned())]);
        Some((vec![text], quoted(said, false, review.now).words))
    };
    done.or_else(said)
        .unwrap_or_else(|| (Vec::new(), tr("ui.logbook.observed")))
}

/// Those of the logbook, in the words of a review: the points are right under.
fn facts(review: &Review<'_>, entry: &BatchEntry) -> Vec<BatchFact> {
    let title = |name: &str| {
        let mut documents = review.task.document_names.iter();
        documents.find(|d| d.name == name).map(|d| d.title.clone())
    };
    let known = batch_facts(entry, title).into_iter();
    known
        .filter(|fact| !matches!(fact.opens, Some(Opens::Points(_))))
        .map(|fact| {
            let files = matches!(fact.opens, Some(Opens::BatchFiles(_)));
            let text = match (files, fact.passed, &entry.facts.tests) {
                (true, ..) => files_text(entry.facts.files.as_ref()),
                (false, Some(_), Some(tests)) => Some(tests_standing(tests, entry.facts.files)),
                _ => None,
            };
            BatchFact {
                text: text.unwrap_or(fact.text),
                ..fact
            }
        })
        .collect()
}

fn reviewer(verdict: &VerdictView) -> ReviewerWords {
    let who = ("who", verdict.agent.clone());
    let count = verdict.points.len();
    let good = verdict.kind == VerdictKind::Approved;
    let text = match (good, count) {
        (true, 0) => trf("ui.guided.reviewer.good", &[who]),
        (false, 0) => trf("ui.guided.reviewer.changes", &[who]),
        (true, _) => trf(
            "ui.guided.reviewer.remarks",
            &[who, ("n", count.to_string())],
        ),
        (false, _) => trf(
            "ui.guided.reviewer.faults",
            &[who, ("n", count.to_string())],
        ),
    };
    ReviewerWords {
        text,
        good,
        open: tr("ui.guided.reviewer.open"),
    }
}
