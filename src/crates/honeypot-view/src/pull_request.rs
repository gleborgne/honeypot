//! "Copy as a pull request description": the text, what it is made of, and who wrote it. HoneyPot
//! makes one alone from the logbook, so there is something to copy at once; the concierge then
//! writes it better. Neither the conversation nor the notes the person kept for themselves are
//! read here.

use std::collections::BTreeSet;

use honeypot_client::board::BoardTask;
use honeypot_client::logbook::{Logbook, PullRequestText};
use honeypot_client::{BeforeLeaving, Proposal};
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::TestResult;
use honeypot_i18n::{current_locale, supported_locales, tr, trn, use_locale_here};

use crate::board::files_text;
use crate::style::AppIcon;

/// The task has something to describe: its work is over, or waits to be read.
pub fn is_offered(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Succeeded | ExecutionStatus::WaitingReview
    )
}

/// What HoneyPot knows of the work.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    title: String,
    now: Option<String>,
    done: Vec<String>,
    left: Vec<String>,
    tests: Option<TestResult>,
    /// The points an agent treated.
    points: usize,
    files: Option<String>,
}

impl Known {
    pub fn of(task: &BoardTask, book: &Logbook) -> Self {
        let notes = || book.entries.iter().filter_map(|entry| entry.note.as_ref());
        let mut done: Vec<String> = Vec::new();
        for line in notes().flat_map(|note| &note.note.done) {
            if !done.contains(line) {
                done.push(line.clone());
            }
        }
        let treated = book.entries.iter().flat_map(|entry| &entry.facts.points);
        Self {
            title: task.title.clone(),
            now: book.standing.as_ref().map(|said| said.text.clone()),
            done,
            // What was left before may be done since: only the last note says it.
            left: notes()
                .next_back()
                .map_or_else(Vec::new, |n| n.note.left.clone()),
            tests: task.glance.tests.clone(),
            points: treated.collect::<BTreeSet<_>>().len(),
            files: files_text(task.glance.files.as_ref()),
        }
    }

    /// Only what was seen to pass: a pull request does not announce failing tests as a check.
    fn checks(&self) -> Vec<String> {
        let tests = self.passed().map(|(count, after)| {
            let key = if after {
                "ui.pr.tests"
            } else {
                "ui.pr.tests_before"
            };
            trn(key, count)
        });
        let points = (self.points > 0).then(|| trn("ui.pr.points", self.points));
        tests.into_iter().chain(points).collect()
    }

    /// How many tests passed, and whether no file changed after them.
    fn passed(&self) -> Option<(u32, bool)> {
        let tests = self.tests.as_ref().filter(|tests| tests.passed)?;
        Some((tests.count?, tests.changes_since == 0))
    }

    /// "In this text": what it was made from, in the language of the app.
    pub fn inside(&self) -> Vec<(AppIcon, String)> {
        let points = (self.points > 0).then(|| trn("ui.pr.inside.points", self.points));
        let tests = self.passed().map(|(n, _)| trn("ui.pr.inside.tests", n));
        [
            (AppIcon::FileRead, Some(tr("ui.pr.inside.logbook"))),
            (AppIcon::Points, points),
            (AppIcon::FileWrite, self.files.clone()),
            (AppIcon::CircleCheck, tests),
        ]
        .into_iter()
        .filter_map(|(icon, text)| Some((icon, text?)))
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub heading: String,
    pub lines: Vec<String>,
}

/// The text as it is shown; [`Description::markdown`] is what is copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    pub title: String,
    pub now: Option<String>,
    pub parts: Vec<Part>,
}

/// The text in `language`: with the words of the concierge when it wrote some, else with those of
/// the logbook. The checks are always the ones HoneyPot saw.
pub fn describe(known: &Known, written: Option<&PullRequestText>, language: &str) -> Description {
    let _spoken = use_locale_here(language);
    let (title, done, left) = match written {
        Some(text) => {
            let (done, left) = lines_of(&text.body);
            (text.title.clone(), done, left)
        }
        None => (known.title.clone(), known.done.clone(), known.left.clone()),
    };
    let parts = [
        ("ui.pr.changes", done),
        ("ui.pr.left", left),
        ("ui.pr.checks", known.checks()),
    ];
    Description {
        title,
        now: known.now.clone(),
        parts: parts
            .into_iter()
            .filter(|(_, lines)| !lines.is_empty())
            .map(|(key, lines)| Part {
                heading: tr(key),
                lines,
            })
            .collect(),
    }
}

/// The body the service gives: what changes, then what is left as boxes to tick.
fn lines_of(body: &str) -> (Vec<String>, Vec<String>) {
    let (mut done, mut left) = (Vec::new(), Vec::new());
    for line in body.lines().map(str::trim).filter(|line| !line.is_empty()) {
        match line.strip_prefix("- [ ] ") {
            Some(line) => left.push(line.to_owned()),
            None => done.push(line.strip_prefix("- ").unwrap_or(line).to_owned()),
        }
    }
    (done, left)
}

impl Description {
    pub fn markdown(&self) -> String {
        format!("# {}\n\n{}", self.title, self.body())
    }

    /// What is sent to the site.
    pub fn proposal(&self, before: BeforeLeaving) -> Proposal {
        Proposal {
            title: self.title.clone(),
            body: self.body(),
            before,
        }
    }

    /// The text under the title: a site has another field for that one.
    pub fn body(&self) -> String {
        let mut blocks: Vec<String> = self.now.iter().cloned().collect();
        for part in &self.parts {
            let lines: Vec<String> = part.lines.iter().map(|l| format!("- {l}")).collect();
            blocks.push(format!("## {}\n\n{}", part.heading, lines.join("\n")));
        }
        blocks.join("\n\n") + "\n"
    }
}

/// Who wrote the text on screen, and what the concierge does meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    /// The concierge writes. The text is the one it wrote before, else that of HoneyPot.
    Writing,
    Concierge,
    /// The concierge did not answer. The text is the same as while it was writing.
    Failed,
    /// HoneyPot: the person copied it before the concierge answered.
    Kept,
}

/// A text of the concierge, and the language it was asked in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub text: PullRequestText,
    pub language: String,
}

/// What the concierge is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// To answer with.
    pub number: u32,
    pub language: String,
    /// Another text than the one it wrote already.
    pub again: bool,
}

/// The text of the dialog over time. A text of the concierge stays until it wrote another one. An
/// answer that comes after a copy changes nothing: what is read is what was copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub author: Author,
    pub written: Option<Written>,
    pub copied: bool,
    /// The question whose answer counts.
    asked: Question,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            author: Author::Writing,
            written: None,
            copied: false,
            asked: Question {
                number: 0,
                language: String::new(),
                again: false,
            },
        }
    }
}

impl Draft {
    /// The person asks for a text.
    pub fn ask(&mut self, language: &str, again: bool) -> Question {
        self.author = Author::Writing;
        self.copied = false;
        self.asked = Question {
            number: self.asked.number + 1,
            language: language.to_owned(),
            again,
        };
        self.asked.clone()
    }

    /// The last question once more.
    pub fn retry(&mut self) -> Question {
        let Question {
            language, again, ..
        } = self.asked.clone();
        self.ask(&language, again)
    }

    /// `None`: the concierge could not write.
    pub fn answer(&mut self, asked: &Question, text: Option<PullRequestText>) {
        if asked.number != self.asked.number || self.author != Author::Writing {
            return;
        }
        let Some(text) = text else {
            self.author = Author::Failed;
            return;
        };
        self.author = Author::Concierge;
        self.written = Some(Written {
            text,
            language: asked.language.clone(),
        });
    }

    pub fn copy(&mut self) {
        self.copied = true;
        if self.author == Author::Writing {
            self.author = match self.written {
                Some(_) => Author::Concierge,
                None => Author::Kept,
            };
        }
    }

    /// The text on screen. One of the concierge stays whole in its language, `language` is for
    /// that of HoneyPot.
    pub fn describe(&self, known: &Known, language: &str) -> Description {
        match &self.written {
            Some(written) => describe(known, Some(&written.text), &written.language),
            None => describe(known, None, language),
        }
    }

    /// The line at the foot of the dialog.
    pub fn author_words(&self) -> String {
        tr(match self.author {
            Author::Writing => "ui.pr.writing",
            Author::Concierge => "ui.pr.written",
            Author::Failed if self.written.is_some() => "ui.pr.failed_again",
            Author::Failed => "ui.pr.failed",
            Author::Kept => "ui.pr.kept",
        })
    }
}

/// The languages a text can be in, by their code, and their names.
pub fn languages() -> Vec<(String, String)> {
    supported_locales()
        .into_iter()
        .map(|code| {
            let name = tr(&format!("ui.pr.language.{code}"));
            (code, name)
        })
        .collect()
}

/// The one chosen last for the project, else that of the app.
pub fn language(chosen: Option<String>) -> String {
    chosen
        .filter(|code| supported_locales().contains(code))
        .unwrap_or_else(current_locale)
}

#[cfg(test)]
mod tests;
