//! What the agents obtained: the tests, the points handled, the documents.

use honeypot_core::projection::{FactKind, FileCount, TaskGlance, TestResult};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::sentence::{Mood, full_stop};
use super::{Say, SayKind};
use crate::thread::excerpt;

/// The last result worth a sentence, and when it came. A test older than the last change says
/// nothing any more.
pub(crate) fn last_result(glance: &TaskGlance) -> Option<(Timestamp, Say)> {
    let tests = glance.tests.as_ref().filter(|t| t.changes_since == 0);
    let tests = tests.map(|t| (t.at, tests_say(t, pass_again(glance, t), glance.files)));
    let point = glance.facts.iter().find_map(|fact| match &fact.kind {
        FactKind::PointDone { number, text } => {
            let text = full_stop(&point_text(*number, text));
            Some((fact.at, Say::plain(SayKind::Result, text)))
        }
        _ => None,
    });
    match (tests, point) {
        (Some(tests), Some(point)) if point.0 > tests.0 => Some(point),
        (tests, point) => tests.or(point),
    }
}

/// The test before this one failed.
fn pass_again(glance: &TaskGlance, tests: &TestResult) -> bool {
    let before = glance.facts.iter().filter(|fact| fact.at < tests.at);
    let mut before = before.filter_map(|fact| match fact.kind {
        FactKind::TestsFailed { .. } => Some(true),
        FactKind::TestsPassed { .. } => Some(false),
        _ => None,
    });
    tests.passed && before.next() == Some(true)
}

/// Nothing was changed: there is no last change to speak of.
fn no_change(files: Option<FileCount>) -> bool {
    files.is_some_and(|files| files.exact && files.count == 0)
}

fn tests_say(tests: &TestResult, again: bool, files: Option<FileCount>) -> Say {
    let short = match tests.count.filter(|_| again) {
        Some(count) => full_stop(&trn("ui.glance.tests.again", count)),
        None if again => full_stop(&tr("ui.glance.tests.again_plain")),
        None => full_stop(&tests_text(tests)),
    };
    let text = if !tests.passed || no_change(files) {
        short.clone()
    } else {
        full_stop(&trf(
            "ui.glance.tests.after_last_change",
            &[("tests", short.trim_end_matches('.').to_owned())],
        ))
    };
    Say {
        short,
        mood: if tests.passed {
            Mood::Good
        } else {
            Mood::Plain
        },
        ..Say::plain(SayKind::Result, text)
    }
}

/// "212 tests passed", "1 test of 213 fails", or the check by its name when it counts nothing.
pub(crate) fn tests_text(tests: &TestResult) -> String {
    let named = |key: &str, plain: &str| match tests.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => trf(key, &[("name", name.to_owned())]),
        _ => tr(plain),
    };
    if tests.passed {
        return match tests.count {
            Some(count) => trn("ui.glance.tests.passed", count),
            None => named(
                "ui.glance.tests.passed_named",
                "ui.glance.tests.passed_plain",
            ),
        };
    }
    match (tests.failed.filter(|n| *n > 0), tests.count) {
        (Some(failed), Some(count)) if count >= failed => trf(
            "ui.glance.tests.failed_of",
            &[
                ("failed", trn("ui.glance.tests.failed", failed)),
                ("total", count.to_string()),
            ],
        ),
        (Some(failed), _) => trn("ui.glance.tests.failed", failed),
        _ => named(
            "ui.glance.tests.failed_named",
            "ui.glance.tests.failed_plain",
        ),
    }
}

/// Whether it still holds: "3 changes since". `files`: those said to be changed next to it.
pub(super) fn tests_note(tests: &TestResult, files: Option<FileCount>) -> Option<String> {
    match (tests.changes_since, tests.passed) {
        (0, true) if no_change(files) => None,
        (0, true) => Some(tr("ui.glance.tests.fresh")),
        (0, false) => None,
        (n, _) => Some(trn("ui.glance.tests.changes", n)),
    }
}

/// The same in one text: "212 tests passed, 3 changes since".
pub(crate) fn tests_standing(tests: &TestResult, files: Option<FileCount>) -> String {
    let words = tests_text(tests);
    if tests.passed && tests.changes_since == 0 && !no_change(files) {
        return trf("ui.glance.tests.after_last_change", &[("tests", words)]);
    }
    match tests_note(tests, files) {
        Some(note) => format!("{words}, {note}"),
        None => words,
    }
}

fn point_text(number: u32, text: &str) -> String {
    trf(
        "ui.glance.point_done",
        &[("number", number.to_string()), ("text", excerpt(text))],
    )
}

/// One fact in a few words, for the small timeline. `None` for one this version cannot read.
pub(super) fn fact_text(kind: &FactKind) -> Option<String> {
    Some(match kind {
        FactKind::TestsPassed { count: Some(count) } => trn("ui.glance.tests.passed", *count),
        FactKind::TestsPassed { count: None } => tr("ui.glance.tests.passed_plain"),
        FactKind::TestsFailed {
            failed: Some(failed),
        } => trn("ui.glance.tests.failed", *failed),
        FactKind::TestsFailed { failed: None } => tr("ui.glance.tests.failed_plain"),
        FactKind::PointDone { number, .. } => trf(
            "ui.glance.point_done_short",
            &[("number", number.to_string())],
        ),
        FactKind::DocumentPublished { title, name } => match title.trim() {
            "" => name.clone(),
            title => title.to_owned(),
        },
        FactKind::StepDone { text } => text.trim().to_owned(),
        FactKind::Unknown => return None,
    })
}
