//! What changed between two versions of a document: by passage, then by word inside a passage.

use honeypot_i18n::{tr, trn};

use crate::alignment::{Change, align};

/// Words compared with others at most, over a whole document, to find the passages that changed. A
/// document written again from end to end reads as "all this became all that" past it.
const MOST_COMPARED: usize = 60_000_000;
/// What two passages cost before their first word is read.
const A_LOOK: usize = 60;

/// Two passages are the same one, changed, when they share this part of their words (percent).
const ALIKE: usize = 40;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compared {
    /// "2 passages changed, 1 removed"; "Nothing changed" when `changes` is 0.
    pub count: String,
    pub changes: usize,
    pub parts: Vec<ComparedPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComparedPart {
    /// Unchanged passages in a row, folded under `label`.
    Same {
        /// "3 parts without a change".
        label: String,
        /// Markdown, when the person unfolds them.
        text: String,
    },
    /// The unchanged title above a change: it says where the reader is.
    Heading(String),
    Changed {
        /// The passage as it is now, with what left it.
        words: Vec<WordPiece>,
        /// Markdown.
        before: String,
        after: String,
    },
    /// Markdown.
    Added(String),
    Removed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordChange {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordPiece {
    pub change: WordChange,
    pub text: String,
}

/// A paragraph, a title, one line of a list, a table or a block of code.
struct Passage {
    /// Markdown.
    text: String,
    /// What is compared: a line cut elsewhere is no change.
    key: String,
}

impl PartialEq for Passage {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Passage {
    fn is_heading(&self) -> bool {
        let level = self.text.len() - self.text.trim_start_matches('#').len();
        (1..=6).contains(&level) && self.text[level..].starts_with(' ')
    }
}

pub fn compare(before: &str, after: &str) -> Compared {
    let (old, new) = (passages(before), passages(after));
    let aligned = align(&old, &new);
    let mut parts = Vec::new();
    let mut left = MOST_COMPARED;
    let (mut changed, mut added, mut removed) = (0, 0, 0);
    let mut rest = aligned.as_slice();
    while let Some((first, _)) = rest.first() {
        let same = *first == Change::Same;
        let run = |(change, _): &&(Change, &Passage)| (*change == Change::Same) == same;
        let (these, after) = rest.split_at(rest.iter().take_while(run).count());
        rest = after;
        if same {
            unchanged(these, !after.is_empty(), &mut parts);
            continue;
        }
        for part in pair(these, &mut left) {
            match part {
                ComparedPart::Changed { .. } => changed += 1,
                ComparedPart::Added(_) => added += 1,
                _ => removed += 1,
            }
            parts.push(part);
        }
    }
    let changes = changed + added + removed;
    Compared {
        count: count_text(changed, added, removed),
        changes,
        parts,
    }
}

/// "2 passages changed, 1 removed": the word "passage" once.
fn count_text(changed: usize, added: usize, removed: usize) -> String {
    let counts = [
        (changed, "ui.document.diff.changed"),
        (added, "ui.document.diff.added"),
        (removed, "ui.document.diff.removed"),
    ];
    let mut words = Vec::new();
    for (count, key) in counts.into_iter().filter(|(count, _)| *count > 0) {
        words.push(match words.is_empty() {
            true => trn(key, count),
            false => trn(&format!("{key}_too"), count),
        });
    }
    if words.is_empty() {
        return tr("ui.document.diff.none");
    }
    words.join(", ")
}

fn unchanged(these: &[(Change, &Passage)], before_change: bool, parts: &mut Vec<ComparedPart>) {
    let heading = these
        .last()
        .filter(|(_, p)| before_change && p.is_heading());
    let folded = &these[..these.len() - usize::from(heading.is_some())];
    if !folded.is_empty() {
        let texts: Vec<&str> = folded.iter().map(|(_, p)| p.text.as_str()).collect();
        parts.push(ComparedPart::Same {
            label: trn("ui.document.diff.same", folded.len()),
            text: joined(&texts),
        });
    }
    parts.extend(heading.map(|(_, p)| ComparedPart::Heading(p.text.clone())));
}

/// The lines of one list stay together.
fn joined(texts: &[&str]) -> String {
    let mut out = String::new();
    for (at, text) in texts.iter().enumerate() {
        if at > 0 {
            let list = item_start(text) && item_start(texts[at - 1]);
            out.push_str(if list { "\n" } else { "\n\n" });
        }
        out.push_str(text);
    }
    out
}

/// A removed passage and an added one that look alike are one passage that changed.
/// `left`: what may still be compared.
fn pair(run: &[(Change, &Passage)], left: &mut usize) -> Vec<ComparedPart> {
    let of = |wanted: Change| {
        let these = run.iter().filter(move |(change, _)| *change == wanted);
        these.map(|(_, passage)| *passage).collect::<Vec<_>>()
    };
    let (removed, added) = (of(Change::Removed), of(Change::Added));
    let words = |passage: &&Passage| passage.key.split_whitespace().count();
    let lengths: Vec<usize> = removed.iter().map(words).collect();
    let mut parts = Vec::new();
    let mut next = 0;
    for new in added {
        // In order: a passage never pairs with one that stands before the last pair.
        let length = words(&new);
        let twin = (next..removed.len()).find(|at| {
            let cost = lengths[*at] * length + A_LOOK;
            let known = *left >= cost;
            *left = left.saturating_sub(cost);
            known && alike(removed[*at], new)
        });
        let Some(at) = twin else {
            parts.push(ComparedPart::Added(new.text.clone()));
            continue;
        };
        let gone = removed[next..at].iter();
        parts.extend(gone.map(|p| ComparedPart::Removed(p.text.clone())));
        parts.push(ComparedPart::Changed {
            words: word_pieces(&removed[at].text, &new.text),
            before: removed[at].text.clone(),
            after: new.text.clone(),
        });
        next = at + 1;
    }
    let gone = removed[next..].iter();
    parts.extend(gone.map(|p| ComparedPart::Removed(p.text.clone())));
    parts
}

fn alike(old: &Passage, new: &Passage) -> bool {
    if old.is_heading() != new.is_heading() {
        return false;
    }
    let old: Vec<&str> = old.key.split_whitespace().collect();
    let new: Vec<&str> = new.key.split_whitespace().collect();
    let common = align(&old, &new)
        .iter()
        .filter(|(change, _)| *change == Change::Same)
        .count();
    common * 200 >= ALIKE * (old.len() + new.len())
}

fn word_pieces(before: &str, after: &str) -> Vec<WordPiece> {
    let (old, new) = (tokens(before), tokens(after));
    let mut pieces: Vec<WordPiece> = Vec::new();
    // What left and what came, kept apart until the next common word: "~old words~ new words".
    let (mut gone, mut come) = (String::new(), String::new());
    let flush = |gone: &mut String, come: &mut String, pieces: &mut Vec<WordPiece>| {
        for (change, text) in [(WordChange::Removed, gone), (WordChange::Added, come)] {
            if !text.is_empty() {
                let text = std::mem::take(text);
                pieces.push(WordPiece { change, text });
            }
        }
    };
    let aligned = align(&old, &new);
    for (at, (change, text)) in aligned.iter().enumerate() {
        match change {
            Change::Removed => gone.push_str(text),
            Change::Added => come.push_str(text),
            Change::Same => {
                // A lone space between two changed words is part of the change.
                let inside = text.trim().is_empty()
                    && !gone.is_empty()
                    && !come.is_empty()
                    && aligned.get(at + 1).is_some_and(|(c, _)| *c != Change::Same);
                if inside {
                    gone.push_str(text);
                    come.push_str(text);
                    continue;
                }
                flush(&mut gone, &mut come, &mut pieces);
                match pieces.last_mut() {
                    Some(last) if last.change == WordChange::Same => last.text.push_str(text),
                    _ => pieces.push(WordPiece {
                        change: WordChange::Same,
                        text: (*text).to_string(),
                    }),
                }
            }
        }
    }
    flush(&mut gone, &mut come, &mut pieces);
    pieces
}

/// The words and the spaces between them, each on its own.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut blank = None;
    for (at, letter) in text.char_indices() {
        let space = letter.is_whitespace();
        if blank.is_some_and(|before| before != space) {
            out.push(&text[start..at]);
            start = at;
        }
        blank = Some(space);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn passages(text: &str) -> Vec<Passage> {
    let mut out = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    let mut fence: Option<&str> = None;
    let mut close = |open: &mut Vec<&str>, code: bool| {
        let text = open.join("\n").trim_end().to_owned();
        open.clear();
        if !text.trim().is_empty() {
            let key = match code {
                true => text.clone(),
                false => text.split_whitespace().collect::<Vec<_>>().join(" "),
            };
            out.push(Passage { text, key });
        }
    };
    for line in text.lines() {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| start.starts_with(m));
        if let Some(opened) = fence {
            open.push(line);
            if mark == Some(opened) {
                fence = None;
                close(&mut open, true);
            }
            continue;
        }
        if mark.is_some() {
            close(&mut open, false);
            fence = mark;
            open.push(line);
            continue;
        }
        if start.is_empty() {
            close(&mut open, false);
            continue;
        }
        let heading = line.starts_with('#');
        if heading || item_start(line) {
            close(&mut open, false);
        }
        open.push(line);
        if heading {
            close(&mut open, false);
        }
    }
    close(&mut open, fence.is_some());
    out
}

/// "- one", "2. two".
fn item_start(line: &str) -> bool {
    let line = line.trim_start();
    if ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark)) {
        return true;
    }
    let after = line.trim_start_matches(|c: char| c.is_ascii_digit());
    after.len() < line.len() && (after.starts_with(". ") || after.starts_with(") "))
}
