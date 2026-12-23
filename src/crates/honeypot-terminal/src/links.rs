//! The web link under the pointer: one a program declared (OSC 8), or an address in the text.

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::point_to_viewport;

/// Rows read above and below the pointer for an address cut by the edge.
const FAR: i32 = 20;

/// A web address and where it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    /// The program shows another text than the address.
    pub hidden: bool,
    /// Row, first column and number of columns of each part on screen.
    pub parts: Vec<(usize, usize, usize)>,
}

pub(crate) fn at<T>(term: &Term<T>, point: Point) -> Option<Link> {
    let line = whole_line(term, point.line);
    let grid = term.grid();
    let (url, hidden, points) = match grid[point].hyperlink() {
        Some(link) => {
            let same = |point: &Point| grid[*point].hyperlink().as_ref() == Some(&link);
            let here = line.iter().position(|p| *p == point)?;
            let points = around(&line, here, same);
            let text: String = points.iter().filter_map(|p| letter(&grid[*p])).collect();
            let url = link.uri().to_owned();
            (url.clone(), text.trim() != url, points)
        }
        None => {
            // A wide character has two cells, and one letter.
            let letters: Vec<(char, Point)> = line
                .iter()
                .filter_map(|p| Some((letter(&grid[*p])?, *p)))
                .collect();
            let text: Vec<char> = letters.iter().map(|(letter, _)| *letter).collect();
            let here = letters.iter().rposition(|(_, p)| *p <= point)?;
            let (start, end) = address(&text, here)?;
            let points = letters[start..end].iter().map(|(_, p)| *p).collect();
            (text[start..end].iter().collect(), false, points)
        }
    };
    is_web(&url).then(|| Link {
        url,
        hidden,
        parts: parts(term, &points),
    })
}

/// Only the web: a program must not make a click open a file or start another program.
fn is_web(url: &str) -> bool {
    let scheme = url.split_once("://").map(|(scheme, _)| scheme);
    scheme.is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The cells of the line through `line`, rows cut by the edge put together.
fn whole_line<T>(term: &Term<T>, line: Line) -> Vec<Point> {
    let last = term.last_column();
    let goes_on = |line: Line| term.grid()[line][last].flags.contains(Flags::WRAPLINE);
    let (mut first, mut end) = (line, line);
    while first > term.topmost_line() && line - first < FAR && goes_on(first - 1i32) {
        first -= 1i32;
    }
    while end < term.bottommost_line() && end - line < FAR && goes_on(end) {
        end += 1i32;
    }
    (first.0..=end.0)
        .flat_map(|row| (0..=last.0).map(move |column| Point::new(Line(row), Column(column))))
        .collect()
}

fn letter(cell: &Cell) -> Option<char> {
    let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
    (!cell.flags.intersects(spacer)).then_some(cell.c)
}

/// The neighbours of `here` that pass `same`.
fn around(line: &[Point], here: usize, same: impl Fn(&Point) -> bool) -> Vec<Point> {
    let start = line[..here]
        .iter()
        .rposition(|p| !same(p))
        .map_or(0, |ix| ix + 1);
    let end = line[here..]
        .iter()
        .position(|p| !same(p))
        .map_or(line.len(), |ix| here + ix);
    line[start..end].to_vec()
}

/// The first and last (excluded) letters of the address over `here`.
fn address(text: &[char], here: usize) -> Option<(usize, usize)> {
    let inside = |c: char| {
        !c.is_whitespace()
            && !c.is_control()
            && !matches!(c, '"' | '<' | '>' | '`' | '|' | '\\' | '^' | '{' | '}')
    };
    let starts = |ix: usize| {
        ["http://", "https://"].iter().any(|scheme| {
            let mut rest = text[ix..].iter();
            scheme
                .chars()
                .all(|c| rest.next().is_some_and(|t| t.eq_ignore_ascii_case(&c)))
        })
    };
    let word = text[..=here]
        .iter()
        .rposition(|c| !inside(*c))
        .map_or(0, |ix| ix + 1);
    let start = (word..=here).rev().find(|ix| starts(*ix)).or_else(|| {
        // Over the first letters of the scheme.
        (word..=here).find(|ix| starts(*ix))
    })?;
    let mut end = text[start..]
        .iter()
        .position(|c| !inside(*c))
        .map_or(text.len(), |ix| start + ix);
    // What closes the sentence is not in the address: "(see https://a.b/c)."
    while let Some(last) = text[start..end].last() {
        let count = |c: char| text[start..end].iter().filter(|t| **t == c).count();
        let drop = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '…' | '»' => true,
            ')' => count(')') > count('('),
            ']' => count(']') > count('['),
            _ => false,
        };
        if !drop {
            break;
        }
        end -= 1;
    }
    let scheme = text[start..].iter().position(|c| *c == '/')? + 2;
    (here < end && end > start + scheme).then_some((start, end))
}

/// The points on screen, put together row by row.
fn parts<T>(term: &Term<T>, points: &[Point]) -> Vec<(usize, usize, usize)> {
    let mut parts: Vec<(usize, usize, usize)> = Vec::new();
    for point in points {
        let Some(at) = point_to_viewport(term.grid().display_offset(), *point) else {
            continue;
        };
        if at.line >= term.screen_lines() {
            continue;
        }
        let column = at.column.0;
        match parts.last_mut().filter(|(row, ..)| *row == at.line) {
            Some((_, first, columns)) => *columns = column + 1 - *first,
            None => parts.push((at.line, column, 1)),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::tests::term;

    fn over(text: &str, row: i32, column: usize) -> Option<Link> {
        at(&term(text), Point::new(Line(row), Column(column)))
    }

    fn url(text: &str, column: usize) -> Option<String> {
        over(text, 0, column).map(|link| link.url)
    }

    #[test]
    fn an_address_is_found_without_what_surrounds_it() {
        let text = "(http://a.b/c).";
        assert_eq!(url(text, 1).as_deref(), Some("http://a.b/c"));
        assert_eq!(url(text, 12).as_deref(), Some("http://a.b/c"));
        assert_eq!(url(text, 0), None);
        assert_eq!(url(text, 13), None);
        assert_eq!(
            url("http://a.b/c_(d)", 9).as_deref(),
            Some("http://a.b/c_(d)")
        );
        assert_eq!(url("see http://", 6), None);
        assert_eq!(url("漢 http://a.b", 5).as_deref(), Some("http://a.b"));
    }

    #[test]
    fn an_address_cut_by_the_edge_is_whole() {
        // 20 columns.
        let link = over("go https://example.org/a/long/one ok", 1, 3).expect("a link");
        assert_eq!(link.url, "https://example.org/a/long/one");
        assert_eq!(link.parts, [(0, 3, 17), (1, 0, 13)]);
        assert!(!link.hidden);
    }

    #[test]
    fn a_declared_link_says_when_its_text_hides_the_address() {
        let link = over("a \x1b]8;;https://x.y/z\x1b\\here\x1b]8;;\x1b\\ b", 0, 4).expect("a link");
        assert_eq!((link.url.as_str(), link.hidden), ("https://x.y/z", true));
        assert_eq!(link.parts, [(0, 2, 4)]);
    }

    #[test]
    fn only_the_web_opens() {
        for uri in ["file:///c:/x.exe", "ms-settings:a", "javascript://x"] {
            let text = format!("\x1b]8;;{uri}\x1b\\here\x1b]8;;\x1b\\");
            assert_eq!(over(&text, 0, 1), None, "{uri}");
        }
    }
}
