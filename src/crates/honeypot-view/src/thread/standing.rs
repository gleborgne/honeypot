//! The text at the top of a task: where it stands, or what was done once it is over.

use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::logbook::{BatchFact, Opens};
use super::page::{Page, written_by};
use super::{recap, summary_document};
use crate::board::{
    action_sentence, at_words, at_work, full_stop, last_result, quoted, tests_standing,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// "Where it stands", or "What was done".
    pub title: String,
    /// Beside the title: "at 10:24"; "Ended: yesterday at 19:02 · 3 agents" once it is over.
    pub when: Option<String>,
    pub text: StandingText,
    /// The text is the result of the tests: whether they passed.
    pub passed: Option<bool>,
    /// "Written by the concierge", "Last words of Dev, at 10:24".
    pub author: Option<String>,
    pub facts: Vec<BatchFact>,
    /// "Before, at 18:43: …": the last note, once the work went further.
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StandingText {
    Plain(String),
    /// The words of an agent, with their quotation marks.
    Quote(String),
    /// The text of this document, without its title ([`super::without_title`]).
    Document {
        name: String,
        /// "Open the summary".
        open: String,
    },
}

/// `None`: nothing is known, the band has no place on the screen.
pub fn standing(page: &Page<'_>) -> Option<Standing> {
    if page.is_over() {
        return Some(what_was_done(page));
    }
    let Some((text, author, at)) = written(page) else {
        return seen(page, None);
    };
    let when = at_words(at, page.now());
    if at_work(&page.row.task) > 0
        && let Some(newer) = seen(page, Some(at))
    {
        let before = trf("ui.standing.before", &[("when", when), ("text", text)]);
        return Some(Standing {
            before: Some(before),
            ..newer
        });
    }
    Some(Standing {
        title: tr("ui.thread.status"),
        when: Some(when),
        text: StandingText::Plain(text),
        passed: None,
        author: Some(author),
        facts: facts(page, true),
        before: None,
    })
}

/// What HoneyPot saw or an agent said, and nobody wrote a note about. `after`: only what came
/// after that note, down to what an agent does now.
fn seen(page: &Page<'_>, after: Option<Timestamp>) -> Option<Standing> {
    let is_newer = |at: Timestamp| after.is_none_or(|after| at > after);
    let now = page.now();
    let glance = &page.row.task.glance;
    let title = tr("ui.thread.status");
    let base = |text, when, author| Standing {
        title: title.clone(),
        when: Some(when),
        text,
        passed: None,
        author,
        facts: facts(page, true),
        before: None,
    };
    if let Some((at, say)) = last_result(glance).filter(|(at, _)| is_newer(*at)) {
        let author = tr("ui.logbook.observed");
        let of_tests = glance.tests.as_ref().filter(|t| t.at == at);
        return Some(Standing {
            facts: facts(page, of_tests.is_none()),
            passed: of_tests.map(|tests| tests.passed),
            ..base(
                StandingText::Plain(say.whole()),
                at_words(at, now),
                Some(author),
            )
        });
    }
    if let Some((words, author, at)) = last_words(page).filter(|(_, _, at)| is_newer(*at)) {
        return Some(base(
            StandingText::Quote(words),
            at_words(at, now),
            Some(author),
        ));
    }
    let doing = glance.action.as_ref().filter(|_| after.is_some());
    let doing = doing.filter(|action| is_newer(action.started_at))?;
    Some(base(
        StandingText::Plain(full_stop(&action_sentence(doing, now)?)),
        at_words(doing.started_at, now),
        Some(tr("ui.logbook.observed")),
    ))
}

fn written(page: &Page<'_>) -> Option<(String, String, Timestamp)> {
    let known = page.logbook.standing.as_ref();
    let known = known.filter(|s| !s.text.trim().is_empty())?;
    let author = written_by(&known.by, known.at, page.now());
    Some((full_stop(&known.text), author, known.at))
}

/// Those of the task, else those of its last batch.
fn last_words(page: &Page<'_>) -> Option<(String, String, Timestamp)> {
    let batches = page.logbook.entries.iter().rev();
    let said = page.row.task.glance.said.as_ref();
    let mut said = said
        .into_iter()
        .chain(batches.filter_map(|e| e.last_words.as_ref()));
    let said = said.find(|said| !said.text.trim().is_empty())?;
    let text = trf("ui.glance.quote", &[("text", said.text.trim().to_owned())]);
    Some((text, quoted(said, false, page.now()).words, said.at))
}

/// The summary, else where the note says it stands, else the last words, else that there is none.
fn what_was_done(page: &Page<'_>) -> Standing {
    let recap = recap(page.row, page.runs, page.thread, page.documents, page.now());
    let recap = recap.unwrap_or_default();
    let (text, author) = if let Some(document) = summary_document(page.documents) {
        let title = document.title.trim().to_owned();
        (
            StandingText::Document {
                name: document.name.clone(),
                open: tr("ui.thread.recap.open"),
            },
            (!title.is_empty()).then(|| trf("ui.standing.from_document", &[("title", title)])),
        )
    } else if let Some((text, author, _)) = written(page) {
        (StandingText::Plain(text), Some(author))
    } else if let Some((words, author, _)) = last_words(page) {
        (StandingText::Quote(words), Some(author))
    } else if let Some(words) = recap.words {
        let text = trf("ui.glance.quote", &[("text", words.trim().to_owned())]);
        (StandingText::Quote(text), None)
    } else {
        (StandingText::Plain(tr("ui.thread.recap.none")), None)
    };
    Standing {
        title: tr("ui.thread.recap"),
        when: Some(recap.facts).filter(|facts| !facts.is_empty()),
        text,
        passed: None,
        author,
        facts: facts(page, true),
        before: None,
    }
}

fn facts(page: &Page<'_>, with_tests: bool) -> Vec<BatchFact> {
    let glance = &page.row.task.glance;
    let tests = glance.tests.as_ref().filter(|_| with_tests);
    let files = glance.files.filter(|files| files.count > 0).map(|files| {
        let key = match files.exact {
            true => "ui.standing.files",
            false => "ui.standing.files_least",
        };
        BatchFact::new(trn(key, files.count), Some(Opens::TaskFiles))
    });
    tests
        .map(|tests| BatchFact::tests(tests_standing(tests, glance.files), tests.passed))
        .into_iter()
        .chain(files)
        .collect()
}
