//! The lines selected in the changes of a review, with the mouse or the keyboard, before they are
//! commented. They stay in one part of one file (between two `@@` lines) and on one side.

use honeypot_client::{DiffKind, DiffLine};
use honeypot_core::NoteLines;

use crate::review_places::{Anchor, Changes, Version, file_path, number};

/// How much code a comment quotes.
const QUOTED_LINES: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Where it began, as a flat line.
    from: usize,
    /// Where it ends now: the line the keyboard moves.
    to: usize,
    /// The side of the two columns; `None` in one column, where the lines tell.
    side: Option<Version>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
}

impl Selection {
    /// One line. `None` when nothing can be said about it.
    pub fn at(changes: &Changes, flat: usize, side: Option<Version>) -> Option<Self> {
        let whole_file = changes.file_at(flat)?.0 == flat;
        (whole_file || on_side(changes.line(flat)?, side)).then_some(Self {
            from: flat,
            to: flat,
            side,
        })
    }

    /// The first line that can be commented from `flat` on.
    pub fn first(changes: &Changes, flat: usize, side: Option<Version>) -> Option<Self> {
        let end = total(changes);
        (flat..end).find_map(|flat| Self::at(changes, flat, side))
    }

    /// The line the keyboard is on.
    pub fn cursor(&self) -> usize {
        self.to
    }

    /// Made in two columns.
    pub fn has_side(&self) -> bool {
        self.side.is_some()
    }

    pub fn is_several(&self) -> bool {
        self.from != self.to
    }

    /// Takes the lines up to this one. It stops at the ends of its part of the file.
    pub fn extend_to(&mut self, changes: &Changes, flat: usize) {
        let Some((first, last)) = part(changes, self.from) else {
            return;
        };
        let wanted = flat.clamp(first, last);
        let on_side = |flat: &usize| changes.line(*flat).is_some_and(|l| on_side(l, self.side));
        // The nearest line of this side, towards the start of the selection.
        let found = if wanted >= self.from {
            (self.from..=wanted).rev().find(on_side)
        } else {
            (wanted..=self.from).find(on_side)
        };
        self.to = found.unwrap_or(self.from);
    }

    /// The next line up or down; with `extend`, the lines on the way are taken too.
    pub fn step(&mut self, changes: &Changes, way: Move, extend: bool) {
        let next = |flat: usize| match way {
            Move::Up => flat.checked_sub(1),
            Move::Down => Some(flat + 1).filter(|flat| *flat < total(changes)),
        };
        let mut flat = self.to;
        while let Some(to) = next(flat) {
            flat = to;
            if let Some(there) = Self::at(changes, flat, self.side) {
                if extend {
                    self.extend_to(changes, flat);
                } else {
                    *self = there;
                }
                return;
            }
        }
        if !extend {
            self.from = self.to;
        }
    }

    /// The line that faces this one on the other side, in two columns.
    pub fn cross(&mut self, changes: &Changes, side: Version) {
        if self.side.is_none() || self.side == Some(side) {
            return;
        }
        let there = |flat| Self::at(changes, flat, Some(side));
        if let Some(same) = there(self.to) {
            *self = same;
            return;
        }
        // A run of removed lines faces the run of added lines after it.
        let Some((first, last)) = part(changes, self.to) else {
            return;
        };
        let kind = |flat: usize| changes.line(flat).map(|l| l.kind);
        let own = kind(self.to);
        let run = (first..=self.to).rev().take_while(|f| kind(*f) == own);
        let run_start = run.last().unwrap_or(self.to);
        let rank = self.to - run_start;
        let faced = match side {
            Version::New => {
                let added = (run_start..=last).find(|f| kind(*f) == Some(DiffKind::Added));
                let context = (run_start..=last).find(|f| kind(*f) == Some(DiffKind::Context));
                added.filter(|a| context.is_none_or(|c| *a < c))
            }
            Version::Old => {
                let before = run_start.checked_sub(1).filter(|f| *f >= first);
                let removed = before.filter(|f| kind(*f) == Some(DiffKind::Removed));
                removed.map(|end| {
                    let run = (first..=end).rev();
                    run.take_while(|f| kind(*f) == Some(DiffKind::Removed))
                        .last()
                        .unwrap_or(end)
                })
            }
        };
        let found = match faced {
            Some(start) => (start..=start + rank).rev().find_map(|flat| {
                let same_run = kind(flat) == kind(start);
                there(flat).filter(|_| same_run)
            }),
            None => (self.to..=last)
                .find_map(there)
                .or_else(|| (first..self.to).rev().find_map(there)),
        };
        if let Some(found) = found {
            *self = found;
        }
    }

    /// Moves to the same line in one column (`None`) or in two.
    pub fn on_columns(self, changes: &Changes, two: bool) -> Option<Self> {
        let side = two.then(|| self.version(changes));
        Self::at(changes, self.to, side)
    }

    /// The side the lines are counted on.
    fn version(&self, changes: &Changes) -> Version {
        if let Some(side) = self.side {
            return side;
        }
        let kind = |flat| changes.line(flat).map(|l| l.kind);
        let decides = |kind: Option<DiffKind>| match kind {
            Some(DiffKind::Removed) => Some(Version::Old),
            Some(DiffKind::Added) => Some(Version::New),
            _ => None,
        };
        decides(kind(self.from))
            .or_else(|| decides(kind(self.to)))
            .unwrap_or(Version::New)
    }

    /// Whether this line is selected, on this side.
    pub fn covers(&self, changes: &Changes, flat: usize, version: Version) -> bool {
        let (first, last) = (self.from.min(self.to), self.from.max(self.to));
        if !(first..=last).contains(&flat) {
            return false;
        }
        match changes.line(flat) {
            None => true,
            Some(line) => version == self.version(changes) && number(line, version).is_some(),
        }
    }

    /// What a comment on it is about, with the code.
    pub fn anchor(&self, changes: &Changes) -> Option<(Anchor, String)> {
        let (start, file) = changes.file_at(self.from)?;
        if self.from == start {
            return changes.anchor_at(start);
        }
        let version = self.version(changes);
        let (first, last) = (self.from.min(self.to), self.from.max(self.to));
        let taken: Vec<&DiffLine> = (first..=last)
            .filter_map(|flat| changes.line(flat))
            .filter(|line| number(line, version).is_some())
            .collect();
        // Lines that did not change are counted in the version the agents have before them.
        let changed = taken.iter().any(|line| line.kind != DiffKind::Context);
        let version = if changed { version } else { Version::New };
        let lines = NoteLines {
            side: changes.side(file, version),
            start: number(taken.first()?, version)?,
            end: number(taken.last()?, version)?,
        };
        let code: Vec<&str> = taken.iter().map(|line| line.text.as_str()).collect();
        let anchor = Anchor {
            path: file_path(file),
            lines: Some(lines),
        };
        Some((anchor, code[..code.len().min(QUOTED_LINES)].join("\n")))
    }
}

fn total(changes: &Changes) -> usize {
    let files = &changes.diff().files;
    files.iter().map(|file| 1 + file.lines.len()).sum()
}

fn on_side(line: &DiffLine, side: Option<Version>) -> bool {
    match side {
        Some(version) => number(line, version).is_some(),
        None => line.kind != DiffKind::Hunk,
    }
}

/// The first and last lines between the `@@` around this one. A path line is alone.
fn part(changes: &Changes, flat: usize) -> Option<(usize, usize)> {
    let (start, file) = changes.file_at(flat)?;
    let Some(at) = flat.checked_sub(start + 1) else {
        return Some((flat, flat));
    };
    let is_hunk = |line: &DiffLine| line.kind == DiffKind::Hunk;
    let before = file.lines[..=at].iter().rposition(is_hunk);
    let after = file.lines[at..].iter().position(is_hunk);
    Some((
        start + 1 + before.map_or(0, |ix| ix + 1),
        start + after.map_or(file.lines.len(), |ix| at + ix),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_places::tests::{on, on_file, two_files};
    use honeypot_core::NoteSide::{New, Old};

    const PATH: &str = "src/a.rs";

    fn changes() -> Changes {
        Changes::all(two_files())
    }

    /// What is selected from one line to another.
    fn picked(from: usize, to: usize, side: Option<Version>) -> (Anchor, String) {
        let changes = changes();
        let mut selection = Selection::at(&changes, from, side).unwrap();
        selection.extend_to(&changes, to);
        selection.anchor(&changes).unwrap()
    }

    #[test]
    fn lines_are_counted_on_the_side_they_are_on() {
        // Flat lines: 0 path, 1 @@, 2 keep, 3 -old, 4 +new, 5 +more, 6 end, 7 @@, 8 far.
        let new = (on(PATH, New, 4, 7), "keep\n  new\n  more\nend".to_owned());
        assert_eq!(picked(2, 6, None), new);
        assert_eq!(picked(6, 2, None), new);
        let two_columns = picked(2, 6, Some(Version::Old));
        assert_eq!(
            two_columns,
            (on(PATH, Old, 4, 6), "keep\n  old\nend".into())
        );
        assert_eq!(picked(3, 6, None).0, on(PATH, Old, 5, 6));
        assert_eq!(picked(2, 3, None).0, on(PATH, Old, 4, 5));
        assert_eq!(picked(4, 5, None).0, on(PATH, New, 5, 6));
        // An unchanged line is named as the agents see it, whatever the column.
        assert_eq!(picked(6, 6, Some(Version::Old)).0, on(PATH, New, 7, 7));
        assert_eq!(picked(0, 5, None).0, on_file(PATH));
    }

    #[test]
    fn a_selection_stays_in_its_part_of_the_file() {
        assert_eq!(picked(4, 16, None).0, on(PATH, New, 5, 7));
        assert_eq!(picked(8, 0, None).0, on(PATH, New, 21, 21));
        // The other column has nothing there: the selection ends before.
        assert_eq!(picked(2, 5, Some(Version::Old)).0, on(PATH, Old, 4, 5));
    }

    #[test]
    fn the_keyboard_walks_the_lines_of_one_side() {
        let changes = changes();
        let mut on_new = Selection::at(&changes, 0, Some(Version::New)).unwrap();
        let mut seen = vec![0];
        for _ in 0..6 {
            on_new.step(&changes, Move::Down, false);
            seen.push(on_new.cursor());
        }
        assert_eq!(seen, [0, 2, 4, 5, 6, 8, 9]);
        on_new.step(&changes, Move::Up, false);
        on_new.step(&changes, Move::Up, false);
        on_new.step(&changes, Move::Up, true);
        assert!(on_new.is_several());
        assert_eq!(on_new.anchor(&changes).unwrap().0, on(PATH, New, 6, 7));
        // Extending does not leave the part; moving starts again from the cursor.
        on_new.step(&changes, Move::Down, true);
        on_new.step(&changes, Move::Down, true);
        assert_eq!(on_new.cursor(), 6);
        on_new.step(&changes, Move::Down, false);
        assert_eq!((on_new.cursor(), on_new.is_several()), (8, false));
        // At the end it stays.
        let mut last = Selection::at(&changes, 17, None).unwrap();
        last.step(&changes, Move::Down, false);
        assert_eq!(last.cursor(), 17);
    }

    #[test]
    fn the_other_column_is_reached_on_the_facing_line() {
        let changes = changes();
        let cross = |flat, from, to| {
            let mut selection = Selection::at(&changes, flat, Some(from)).unwrap();
            selection.cross(&changes, to);
            (selection.cursor(), selection.side)
        };
        let (old, new) = (Version::Old, Version::New);
        assert_eq!(cross(2, new, old), (2, Some(old)));
        assert_eq!(cross(3, old, new), (4, Some(new)));
        assert_eq!(cross(4, new, old), (3, Some(old)));
        assert_eq!(cross(5, new, old), (3, Some(old)));
        assert_eq!(cross(0, new, old), (0, Some(old)));
        // One column has no other side.
        let mut one = Selection::at(&changes, 3, None).unwrap();
        one.cross(&changes, new);
        assert_eq!(one.cursor(), 3);
        assert_eq!(one.on_columns(&changes, true).unwrap().side, Some(old));
    }

    #[test]
    fn only_the_selected_lines_are_drawn_as_such() {
        let changes = changes();
        let mut selection = Selection::at(&changes, 2, None).unwrap();
        selection.extend_to(&changes, 5);
        let drawn: Vec<usize> = (0..9)
            .filter(|flat| selection.covers(&changes, *flat, Version::New))
            .collect();
        assert_eq!(drawn, [2, 4, 5]);
        assert!(!selection.covers(&changes, 3, Version::Old));
        assert_eq!(Selection::first(&changes, 7, None).unwrap().cursor(), 8);
        assert_eq!(Selection::at(&changes, 7, None), None);
    }
}
