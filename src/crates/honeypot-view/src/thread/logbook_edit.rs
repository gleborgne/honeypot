//! The correction of a card of the logbook: what the person types, and whether it can be saved.

use honeypot_core::batch::BatchNote;
use honeypot_core::projection::BatchEntry;
use honeypot_i18n::{tr, trf};

use super::asked::all_asked;
use super::page::Page;
use honeypot_core::same_question;

/// What the service takes in one part of a card.
const MAX_LINES: usize = 20;
const MAX_CHARS: usize = 500;

/// One line of a field is one line of the card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoteDraft {
    pub done: String,
    pub left: String,
    pub now: String,
    /// The questions: shown, never edited.
    pub decide: Vec<Kept>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub text: String,
    /// "Question of Dev: its text does not change".
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotePart {
    Done,
    Left,
    Now,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteFault {
    /// Nothing is written.
    Empty,
    TooManyLines(NotePart),
    LineTooLong(NotePart),
}

impl NotePart {
    pub fn label(self) -> String {
        tr(match self {
            Self::Done => "ui.logbook.part.done",
            Self::Left => "ui.logbook.part.left",
            Self::Now => "ui.logbook.part.now",
        })
    }
}

impl NoteFault {
    /// The field to mark.
    pub fn part(self) -> NotePart {
        match self {
            Self::Empty => NotePart::Done,
            Self::TooManyLines(part) | Self::LineTooLong(part) => part,
        }
    }

    pub fn words(self) -> String {
        match self {
            Self::Empty => tr("ui.logbook.fault.empty"),
            Self::TooManyLines(NotePart::Now) => tr("ui.logbook.fault.one_line"),
            Self::TooManyLines(_) => {
                trf("ui.logbook.fault.lines", &[("max", MAX_LINES.to_string())])
            }
            Self::LineTooLong(_) => {
                trf("ui.logbook.fault.chars", &[("max", MAX_CHARS.to_string())])
            }
        }
    }
}

impl NoteDraft {
    pub fn of(entry: &BatchEntry, page: &Page<'_>) -> Self {
        let Some(record) = &entry.note else {
            return Self::default();
        };
        let asked = all_asked(page);
        let kept = |text: &String| {
            let question = asked.iter().find(|q| same_question(&q.text, text));
            Kept {
                text: text.clone(),
                why: match question.and_then(|q| q.who.clone()) {
                    Some(who) => trf("ui.logbook.kept_of", &[("who", who)]),
                    None => tr("ui.logbook.kept"),
                },
            }
        };
        let note = &record.note;
        Self {
            done: note.done.join("\n"),
            left: note.left.join("\n"),
            now: note.now.clone().unwrap_or_default(),
            decide: note.decide.iter().map(kept).collect(),
        }
    }

    /// The note to save, or what to correct first. Without a word on where the task stands, the
    /// first line of what was done says it: the text above the logbook follows the correction.
    pub fn note(&self) -> Result<BatchNote, NoteFault> {
        let done = part(&self.done, NotePart::Done, MAX_LINES)?;
        let left = part(&self.left, NotePart::Left, MAX_LINES)?;
        let now = part(&self.now, NotePart::Now, 1)?.pop();
        if done.is_empty() && left.is_empty() && now.is_none() {
            return Err(NoteFault::Empty);
        }
        Ok(BatchNote {
            focus: None,
            now: now.or_else(|| done.first().cloned()),
            done,
            left,
            decide: self.decide.iter().map(|kept| kept.text.clone()).collect(),
        })
    }

    /// Something would be lost by leaving.
    pub fn changed(&self, entry: &BatchEntry) -> bool {
        let lines = |text: &str| part(text, NotePart::Done, usize::MAX).unwrap_or_default();
        let note = entry.note.as_ref().map(|n| n.note.clone());
        let note = note.unwrap_or_default();
        let same = |typed: &str, known: &[String]| lines(typed) == lines(&known.join("\n"));
        !(same(&self.done, &note.done)
            && same(&self.left, &note.left)
            && same(&self.now, note.now.as_slice()))
    }
}

fn part(text: &str, part: NotePart, max: usize) -> Result<Vec<String>, NoteFault> {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let lines: Vec<String> = lines.map(str::to_owned).collect();
    if lines.len() > max {
        return Err(NoteFault::TooManyLines(part));
    }
    // An old text that is longer than the limit never reaches here: the service cuts it.
    if max != usize::MAX && lines.iter().any(|line| line.chars().count() > MAX_CHARS) {
        return Err(NoteFault::LineTooLong(part));
    }
    Ok(lines)
}
