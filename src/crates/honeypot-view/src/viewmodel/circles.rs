//! The words of an agent that goes in circles: what shows it, and each of its tries.

use honeypot_client::{CirclesCause, StallDetails};
use honeypot_i18n::{tr, trf, trn};

use super::local_clock;

/// The words of a check that is no test. Any other one is called "the same test".
const OTHER_CHECKS: &[&str] = &[
    "build", "check", "clippy", "compil", "fmt", "format", "lint", "tsc", "type",
];

/// The last word of the keys that tell this circle, with its count and its subject.
fn kind(details: &StallDetails) -> (&'static str, u32, Option<&str>) {
    let count = details
        .count
        .unwrap_or(details.attempts.len().try_into().unwrap_or(0));
    let subject = details.subject.as_deref().map(str::trim);
    let subject = subject.filter(|s| !s.is_empty());
    let (Some(cause), 2..) = (details.cause, count) else {
        return ("unknown", count, None);
    };
    let is_test = subject.is_none_or(|name| {
        let name = name.to_lowercase();
        name.contains("test") || !OTHER_CHECKS.iter().any(|word| name.contains(word))
    });
    match cause {
        CirclesCause::SameCheck if is_test => ("test", count, subject),
        CirclesCause::SameCheck => ("check", count, subject),
        CirclesCause::SameFile => ("file", count, subject),
        CirclesCause::Compactions => ("compactions", count, None),
    }
}

/// What shows it: "the same test has failed 4 times, “reads a ticket without a title”.".
/// `whole`: with the name of the test or of the file.
pub fn circles_reason_with(
    translate: &super::decisions::TranslateFn<'_>,
    details: &StallDetails,
    whole: bool,
) -> String {
    let (kind, count, subject) = kind(details);
    let key = format!("ui.stall.circles.{kind}");
    let count = ("count", count.to_string());
    match subject.filter(|_| whole) {
        Some(subject) => translate(
            &format!("{key}_named"),
            &[count, ("subject", subject.to_owned())],
        ),
        None => translate(&key, &[count]),
    }
}

/// [`circles_reason_with`] in the language of the UI.
pub fn circles_reason(details: &StallDetails, whole: bool) -> String {
    circles_reason_with(&honeypot_i18n::translate, details, whole)
}

/// The same for one line of a list, after "Going in circles:": "same test, 4 tries".
pub(crate) fn circles_short(details: &StallDetails) -> String {
    let (kind, count, _) = kind(details);
    trf(
        &format!("ui.stall.circles.short.{kind}"),
        &[("count", count.to_string())],
    )
}

/// The same with its agent, for the card of the alert: "Reading the tickets has failed the same
/// test 4 times: “reads a ticket without a title”.".
pub fn circles_sentence(who: &str, details: &StallDetails) -> String {
    let (kind, count, subject) = kind(details);
    let mut args = vec![("who", who.to_owned()), ("count", count.to_string())];
    let mut key = format!("ui.stall.circles.who.{kind}");
    if let Some(subject) = subject {
        key.push_str("_named");
        args.push(("subject", subject.to_owned()));
    }
    trf(&key, &args)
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
