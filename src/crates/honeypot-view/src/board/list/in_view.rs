//! Which lines of a long list are drawn: those in view, and some around. The others leave their
//! room, so that the page scrolls as if they were there.

use std::ops::Range;

/// How far around what is in view the lines are still drawn. The keyboard, the wheel and a band
/// that comes over the list move less than this at once.
const AROUND: f32 = 320.;

/// Measured on the screen: a line has the height its text needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heights {
    pub heading: f32,
    pub line: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    /// The heading of a section: always drawn, Tab goes through them.
    Heading(usize),
    /// A section, and one of its lines.
    Line(usize, usize),
    /// The room of this many lines.
    Room(usize),
}

/// `lines`: how many each section shows. `view`: what is in view, from the top of the list.
/// `keeps`: a line that is drawn wherever it is.
pub fn pieces(
    lines: &[usize],
    heights: Heights,
    view: &Range<f32>,
    keeps: impl Fn(usize, usize) -> bool,
) -> Vec<Piece> {
    let (from, to) = (view.start - AROUND, view.end + AROUND);
    let mut pieces = Vec::new();
    let mut top = 0.;
    for (section, count) in lines.iter().enumerate() {
        pieces.push(Piece::Heading(section));
        top += heights.heading;
        for line in 0..*count {
            let end = top + heights.line;
            if end >= from && top <= to || keeps(section, line) {
                pieces.push(Piece::Line(section, line));
            } else if let Some(Piece::Room(room)) = pieces.last_mut() {
                *room += 1;
            } else {
                pieces.push(Piece::Room(1));
            }
            top = end;
        }
    }
    pieces
}

/// Nothing is measured yet, or the list is new: every line.
pub fn all(lines: &[usize]) -> Vec<Piece> {
    let sections = lines.iter().enumerate();
    sections
        .flat_map(|(section, count)| {
            let lines = (0..*count).map(move |line| Piece::Line(section, line));
            [Piece::Heading(section)].into_iter().chain(lines)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEIGHTS: Heights = Heights {
        heading: 40.,
        line: 40.,
    };

    fn rooms(pieces: &[Piece]) -> Vec<usize> {
        let rooms = pieces.iter().filter_map(|piece| match piece {
            Piece::Room(lines) => Some(*lines),
            _ => None,
        });
        rooms.collect()
    }

    /// Every line is there once, drawn or as room.
    fn count(pieces: &[Piece]) -> usize {
        let drawn = pieces.iter().filter(|p| matches!(p, Piece::Line(..)));
        drawn.count() + rooms(pieces).iter().sum::<usize>()
    }

    #[test]
    fn a_short_list_is_drawn_whole() {
        let lines = [7, 4, 3];
        let pieces = pieces(&lines, HEIGHTS, &(0. ..800.), |_, _| false);
        assert_eq!(pieces, all(&lines));
    }

    #[test]
    fn far_lines_leave_their_room_and_the_headings_stay() {
        let lines = [60, 20, 40];
        let shown = pieces(&lines, HEIGHTS, &(1200. ..2000.), |_, _| false);
        // 880 to 2320: 36 lines and a bit on each side.
        assert_eq!(shown[1], Piece::Room(20));
        assert_eq!(shown[2], Piece::Line(0, 20));
        assert_eq!(rooms(&shown), [20, 2, 20, 40]);
        assert_eq!(count(&shown), 120);
        let headings = shown.iter().filter(|p| matches!(p, Piece::Heading(_)));
        assert_eq!(headings.count(), 3);
    }

    #[test]
    fn the_chosen_line_is_drawn_wherever_it_is() {
        let shown = pieces(&[100], HEIGHTS, &(0. ..400.), |_, line| line == 90);
        assert!(shown.contains(&Piece::Line(0, 90)));
        assert_eq!(shown.last(), Some(&Piece::Room(9)));
        assert_eq!(count(&shown), 100);
    }
}
