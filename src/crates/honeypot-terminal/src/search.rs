//! The search in the text of a terminal, its past included. It starts from the end: the last
//! match is the first one shown.

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// Longer texts are cut: the search machine grows with them.
const LONGEST: usize = 200;

/// Words looked for, how many times they are there, and the match shown.
pub struct Finder {
    /// `None`: nothing to look for.
    regex: Option<RegexSearch>,
    total: usize,
    at: usize,
    /// Where the match shown starts, counted from the oldest line.
    here: Option<(i32, usize)>,
}

impl Finder {
    /// Looks for the text as it is written, capitals or not.
    pub fn new(words: &str) -> Self {
        let mut pattern = String::from("(?i)");
        for letter in words.chars().take(LONGEST) {
            // `\<` and `\>` are the edges of a word.
            if letter.is_ascii_punctuation() && !matches!(letter, '<' | '>') {
                pattern.push('\\');
            }
            pattern.push(letter);
        }
        Self {
            regex: (!words.is_empty())
                .then(|| RegexSearch::new(&pattern).ok())
                .flatten(),
            total: 0,
            at: 0,
            here: None,
        }
    }

    pub fn total(&self) -> usize {
        self.total
    }

    /// The match shown, from 0 for the oldest.
    pub fn at(&self) -> usize {
        self.at
    }

    fn between<T>(&mut self, term: &Term<T>, first: Line, last: Line) -> Vec<Match> {
        let start = Point::new(first, Column(0));
        let end = Point::new(last, term.last_column());
        self.regex.as_mut().map_or_else(Vec::new, |regex| {
            RegexIter::new(start, end, Direction::Right, term, regex).collect()
        })
    }

    /// Counts again: the text changed. The match shown stays the same one.
    pub(crate) fn count<T>(&mut self, term: &Term<T>) -> Vec<Match> {
        let hits = self.between(term, term.topmost_line(), term.bottommost_line());
        self.total = hits.len();
        let last = hits.len().saturating_sub(1);
        self.at = self.here.map_or(last, |here| {
            hits.partition_point(|hit| from_oldest(term, hit) < here)
                .min(last)
        });
        self.here = hits.get(self.at).map(|hit| from_oldest(term, hit));
        hits
    }

    /// Goes `by` matches further (to the oldest when negative), round the ends, and brings the
    /// match on screen.
    pub(crate) fn step<T: EventListener>(&mut self, term: &mut Term<T>, by: isize) {
        let hits = self.count(term);
        if hits.is_empty() {
            return;
        }
        self.at = (self.at as isize + by).rem_euclid(hits.len() as isize) as usize;
        let hit = &hits[self.at];
        self.here = Some(from_oldest(term, hit));
        let back = term.grid().display_offset() as i32;
        let (row, rows) = (hit.start().line.0 + back, term.screen_lines() as i32);
        if !(0..rows).contains(&row) {
            term.scroll_display(Scroll::Delta(rows / 2 - row));
        }
    }

    /// The matches on screen, and which one is the one shown.
    pub(crate) fn on_screen<T>(&mut self, term: &Term<T>) -> Vec<(Match, bool)> {
        let first = Line(-(term.grid().display_offset() as i32));
        let last = first + (term.screen_lines() - 1);
        // A match may start on the row above and go on here.
        let above = (first - 1i32).max(term.topmost_line());
        let below = (last + 1i32).min(term.bottommost_line());
        let here = self.here;
        self.between(term, above, below)
            .into_iter()
            .map(|hit| {
                let shown = Some(from_oldest(term, &hit)) == here;
                (hit, shown)
            })
            .collect()
    }
}

/// Lines are numbered from the bottom screen: a line of the past changes its number each time
/// the text moves up. Counted from the oldest one, it does not.
fn from_oldest<T>(term: &Term<T>, hit: &Match) -> (i32, usize) {
    let start = hit.start();
    (start.line.0 + term.history_size() as i32, start.column.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::tests::{feed, term};

    fn found(words: &str, text: &str) -> usize {
        let mut finder = Finder::new(words);
        finder.count(&term(text));
        finder.total()
    }

    #[test]
    fn words_are_found_as_written_capitals_or_not() {
        assert_eq!(found("error", "Error: an ERROR\r\nno"), 2);
        assert_eq!(found("a.b", "a.b axb"), 1);
        assert_eq!(found("(x) [y]", "(x) [y]"), 1);
        assert_eq!(found("é漢", "É漢"), 1);
        assert_eq!(found("", "abc"), 0);
        assert_eq!(found("z", "abc"), 0);
        for sign in (' '..='~').filter(char::is_ascii_punctuation) {
            let words = format!("a{sign}b");
            assert_eq!(found(&words, &format!("ab {words}")), 1, "{words}");
        }
    }

    #[test]
    fn a_text_cut_by_the_edge_is_found() {
        // 20 columns.
        assert_eq!(found("needle", "0123456789012345needle"), 1);
        // Two lines are not one text.
        assert_eq!(found("needle", "nee\r\ndle"), 0);
    }

    #[test]
    fn the_search_starts_from_the_end_and_goes_round() {
        let mut term = term("x1\r\nx2\r\n3\r\n4\r\n5\r\nx6");
        let mut finder = Finder::new("x");
        finder.step(&mut term, 0);
        assert_eq!((finder.at(), finder.total()), (2, 3));
        assert_eq!(term.grid().display_offset(), 0);
        finder.step(&mut term, -1);
        assert_eq!(finder.at(), 1);
        assert!(term.grid().display_offset() > 0, "it comes on screen");
        assert!(finder.on_screen(&term).iter().any(|(_, shown)| *shown));
        finder.step(&mut term, 2);
        assert_eq!(finder.at(), 0);
    }

    #[test]
    fn the_match_shown_stays_the_same_when_the_text_moves_up() {
        let mut term = term("x1\r\nx2\r\nx3");
        let mut finder = Finder::new("x");
        finder.step(&mut term, 0);
        finder.step(&mut term, -1);
        assert_eq!(finder.at(), 1);
        feed(&mut term, "\r\n4\r\nx5\r\nx6");
        let shown = |finder: &mut Finder, term: &_| {
            let hits = finder.on_screen(term);
            hits.iter().filter(|(_, shown)| *shown).count()
        };
        finder.count(&term);
        assert_eq!((finder.at(), finder.total()), (1, 5));
        term.scroll_display(Scroll::Top);
        assert_eq!(shown(&mut finder, &term), 1);
    }
}
