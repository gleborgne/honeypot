//! The words of a source file that deserve a colour: keywords, strings, comments…
//!
//! No drawing and no colour here: the app gives one to each [`Word`]. A big file takes a moment,
//! so call [`paint`] away from the window thread.

use std::ops::Range;

mod languages;
mod markdown;
mod words;

pub use languages::Language;
pub use markdown::{Mark, markdown};
pub use words::Word;

use syntect::parsing::{ParseState, ScopeStack};
use words::Names;

/// The coloured pieces of a line, in order, in bytes.
pub type Pieces = Vec<(Range<usize>, Word)>;

/// Lines read; the end of a longer file stays plain.
const MOST_LINES: usize = 20_000;

/// Longest line read, in bytes: a minified file has one line of a megabyte.
const LONGEST: usize = 5_000;

/// Which version of a file has a line, in a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Both,
    Old,
    New,
    /// Not a line of the file: a gap between two parts.
    Gap,
}

/// The coloured pieces of each line of one file, or of its diff. As many as the lines.
pub fn paint(path: &str, lines: &[(Side, &str)]) -> Vec<Pieces> {
    let first = lines.iter().find(|(side, _)| *side != Side::Gap);
    let Some(language) = Language::of(path, first.map_or("", |(_, text)| text)) else {
        return vec![Pieces::new(); lines.len()];
    };
    let mut names = Names::default();
    let mut new = Reader::new(language);
    // The old file, only while it differs from the new one.
    let mut old: Option<Reader> = None;
    let mut painted: Vec<Pieces> = lines
        .iter()
        .take(MOST_LINES)
        .map(|(side, text)| match side {
            Side::Gap => {
                new = Reader::new(language);
                old = None;
                Pieces::new()
            }
            Side::New => {
                old.get_or_insert_with(|| new.clone());
                new.read(text, &mut names)
            }
            Side::Old => old
                .get_or_insert_with(|| new.clone())
                .read(text, &mut names),
            Side::Both => {
                let pieces = new.read(text, &mut names);
                if let Some(other) = &mut old {
                    other.read(text, &mut names);
                    if *other == new {
                        old = None;
                    }
                }
                pieces
            }
        })
        .collect();
    painted.resize(lines.len(), Pieces::new());
    painted
}

/// Where the reading of a file is: inside a comment, a string…
#[derive(Clone)]
struct Reader {
    language: Language,
    state: ParseState,
    stack: ScopeStack,
}

impl PartialEq for Reader {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state && self.stack == other.stack
    }
}

impl Reader {
    fn new(language: Language) -> Self {
        Self {
            language,
            state: ParseState::new(language.grammar),
            stack: ScopeStack::new(),
        }
    }

    fn read(&mut self, text: &str, names: &mut Names) -> Pieces {
        let mut pieces = Pieces::new();
        self.visit(text, |range, stack| {
            let Some(piece) = text.get(range.clone()).filter(|p| !p.trim().is_empty()) else {
                return;
            };
            if let Some(word) = names.word(stack, piece) {
                match pieces.last_mut() {
                    Some((last, same)) if last.end == range.start && *same == word => {
                        last.end = range.end
                    }
                    _ => pieces.push((range, word)),
                }
            }
        });
        pieces
    }

    fn visit(&mut self, text: &str, mut emit: impl FnMut(Range<usize>, &ScopeStack)) {
        if text.len() > LONGEST {
            return;
        }
        // The grammars want the end of the line.
        let line = format!("{text}\n");
        // A line the grammar cannot read stays plain; the next one goes on from there.
        let Ok(changes) = self.state.parse_line(&line, self.language.set) else {
            return;
        };
        let mut from = 0;
        for (at, change) in changes {
            let at = at.min(text.len());
            if from < at {
                emit(from..at, &self.stack);
            }
            from = from.max(at);
            // Fails only on a broken grammar: the names are then those before.
            let _ = self.stack.apply(&change);
        }
        if from < text.len() {
            emit(from..text.len(), &self.stack);
        }
    }
}

#[cfg(test)]
mod tests;
