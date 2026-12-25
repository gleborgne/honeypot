//! The words of an agent that goes in circles: what shows it, and each of its tries.

use honeypot_client::{CirclesCause, StallDetails};
use honeypot_i18n::{tr, trf, trn};

use super::local_clock;

/// The words of a check that is no test. Any other one is called "the same test".
const OTHER_CHECKS: &[&str] = &[
    "build", "check", "clippy", "compil", "fmt", "format", "lint", "tsc", "type",
];

/// What shows it: "the same test has failed 4 times, “reads a ticket without a title”.".
/// `whole`: with the name of the test or of the file.
pub fn circles_reason_with(
    translate: &super::decisions::TranslateFn<'_>,
    details: &StallDetails,
    whole: bool,
) -> String {
    let count = details
        .count
        .unwrap_or(details.attempts.len().try_into().unwrap_or(0));
    let subject = details.subject.as_deref().map(str::trim);
    let subject = subject.filter(|s| !s.is_empty());
    let (Some(cause), 2..) = (details.cause, count) else {
        return translate("ui.stall.circles.unknown", &[]);
    };
    let is_test = subject.is_none_or(|name| {
        let name = name.to_lowercase();
        name.contains("test") || !OTHER_CHECKS.iter().any(|word| name.contains(word))
    });
    let (plain, named) = match cause {
        CirclesCause::SameCheck if is_test => {
            ("ui.stall.circles.test", "ui.stall.circles.test_named")
        }
        CirclesCause::SameCheck => ("ui.stall.circles.check", "ui.stall.circles.check_named"),
        CirclesCause::SameFile => ("ui.stall.circles.file", "ui.stall.circles.file_named"),
        CirclesCause::Compactions => (
            "ui.stall.circles.compactions",
            "ui.stall.circles.compactions",
        ),
    };
    let count = ("count", count.to_string());
    match subject.filter(|_| whole) {
        Some(subject) => translate(named, &[count, ("subject", subject.to_owned())]),
        None => translate(plain, &[count]),
    }
}

/// [`circles_reason_with`] in the language of the UI.
pub fn circles_reason(details: &StallDetails, whole: bool) -> String {
    circles_reason_with(&honeypot_i18n::translate, details, whole)
}

/// One try, for the card of the alert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    /// "10:41".
    pub time: String,
    /// What failed, or "Same failure" when it is what failed the time before.
    pub what: String,
    /// "Changed just before: src/ticket.rs"; `None` when nothing was.
    pub changed: Option<String>,
    /// All in one line, for the phone: "Same failure, after src/ticket.rs".
    pub line: String,
}

/// The tries, latest first.
pub fn attempts(details: &StallDetails) -> Vec<Attempt> {
    let tries = &details.attempts;
    let lines = tries.iter().enumerate().map(|(ix, attempt)| {
        let before = ix.checked_sub(1).and_then(|ix| tries.get(ix));
        let what = match before.is_some_and(|b| b.text == attempt.text) {
            true => tr("ui.stall.try.same"),
            false => attempt.text.trim().to_owned(),
        };
        let files = first_names(&attempt.files);
        let say = |key: &str, files: String| trf(key, &[("what", what.clone()), ("files", files)]);
        Attempt {
            time: local_clock(attempt.at),
            changed: files.clone().map(|f| say("ui.stall.try.changed", f)),
            line: files.map_or_else(|| what.clone(), |f| say("ui.stall.try.line", f)),
            what,
        }
    });
    let mut lines: Vec<Attempt> = lines.collect();
    lines.reverse();
    lines
}

/// "a", "a and b", "a and 3 others".
pub(crate) fn first_names(names: &[String]) -> Option<String> {
    let first = names.first()?.clone();
    Some(match names {
        [_] => first,
        [_, second] => trf(
            "ui.glance.two_names",
            &[("first", first), ("second", second.clone())],
        ),
        _ => format!("{first} {}", trn("ui.board.ask.others", names.len() - 1)),
    })
}

#[cfg(test)]
mod tests;
