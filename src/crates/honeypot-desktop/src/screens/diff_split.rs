//! Side-by-side diff (review, wide windows): the old file on the left, the new one on the right.
//!
//! A run of removed lines followed by a run of added lines is one change: its lines face each
//! other row by row, and the shorter side leaves blank cells. Context lines sit on both sides.

use std::collections::HashMap;
use std::ops::Range;

use gpui_kit::*;

use honeypot_client::{DiffData, DiffKind, DiffLine};
use honeypot_ui::theme::{self, c};
use honeypot_view::review_files;
use honeypot_view::viewmodel;

/// One cell of a side: its line number, kind (context, removed or added) and text.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitCell {
    pub number: Option<u32>,
    pub kind: DiffKind,
    pub text: String,
    /// Its place in the flat diff: the colours are in that order.
    pub flat: usize,
}

/// One row of the side-by-side diff.
#[derive(Debug, Clone, PartialEq)]
pub enum SplitRow {
    /// The path of a file, or a `@@` hunk header, by its place in the flat diff: one band across
    /// both sides.
    Header(usize),
    /// The old line on the left, the new one on the right; `None` leaves the cell blank.
    Pair {
        old: Option<SplitCell>,
        new: Option<SplitCell>,
    },
}

/// The rows of a whole diff, and the index of each file's first row (for the file list).
pub fn split_rows(diff: &DiffData) -> (Vec<SplitRow>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut starts = Vec::with_capacity(diff.files.len());
    let mut flat = 0;
    for file in &diff.files {
        starts.push(rows.len());
        rows.push(SplitRow::Header(flat));
        // The path has its own line in the flat diff.
        pair_lines(&file.lines, flat + 1, &mut rows);
        flat += 1 + file.lines.len();
    }
    (rows, starts)
}

/// Index of each file's path line in the unified (flat) diff.
pub fn unified_starts(diff: &DiffData) -> Vec<usize> {
    let mut start = 0;
    diff.files
        .iter()
        .map(|file| {
            let line = start;
            start += 1 + file.lines.len();
            line
        })
        .collect()
}

fn pair_lines(lines: &[DiffLine], first: usize, rows: &mut Vec<SplitRow>) {
    let mut removed: Vec<SplitCell> = Vec::new();
    let mut added: Vec<SplitCell> = Vec::new();
    let flush = |removed: &mut Vec<SplitCell>, added: &mut Vec<SplitCell>, rows: &mut Vec<_>| {
        let len = removed.len().max(added.len());
        let mut old = removed.drain(..);
        let mut new = added.drain(..);
        for _ in 0..len {
            rows.push(SplitRow::Pair {
                old: old.next(),
                new: new.next(),
            });
        }
    };
    for (line, flat) in lines.iter().zip(first..) {
        match line.kind {
            DiffKind::Removed => {
                // A removal after additions starts a new change.
                if !added.is_empty() {
                    flush(&mut removed, &mut added, rows);
                }
                removed.push(SplitCell {
                    number: line.old_no,
                    kind: DiffKind::Removed,
                    text: line.text.clone(),
                    flat,
                });
            }
            DiffKind::Added => added.push(SplitCell {
                number: line.new_no,
                kind: DiffKind::Added,
                text: line.text.clone(),
                flat,
            }),
            DiffKind::Context => {
                flush(&mut removed, &mut added, rows);
                let cell = |number| SplitCell {
                    number,
                    kind: DiffKind::Context,
                    text: line.text.clone(),
                    flat,
                };
                rows.push(SplitRow::Pair {
                    old: Some(cell(line.old_no)),
                    new: Some(cell(line.new_no)),
                });
            }
            DiffKind::Hunk => {
                flush(&mut removed, &mut added, rows);
                rows.push(SplitRow::Header(flat));
            }
        }
    }
    flush(&mut removed, &mut added, rows);
}

/// The lines that face each other: a long one goes on under itself, and the other side is as tall.
/// `text` gives the code of a cell. `place` finishes each cell, from its line in the flat diff and
/// `true` on the side of the new file.
pub fn pair_element(
    old: Option<&SplitCell>,
    new: Option<&SplitCell>,
    text: &dyn Fn(&SplitCell) -> StyledText,
    place: &dyn Fn(usize, bool, Div) -> AnyElement,
) -> Div {
    let half = |cell: Option<&SplitCell>, newer| {
        let half = side(cell, text);
        match cell {
            Some(cell) => place(cell.flat, newer, half),
            None => half.into_any_element(),
        }
    };
    div()
        .min_h(px(theme::ROW_HEIGHT))
        .line_height(px(theme::ROW_HEIGHT))
        .w_full()
        .flex()
        .child(half(old, false))
        .child(div().w(px(1.)).flex_none().bg(c(theme::BORDER)))
        .child(half(new, true))
}

/// Half a row: line number, sign and text; a missing line is a quiet blank cell.
fn side(cell: Option<&SplitCell>, text: &dyn Fn(&SplitCell) -> StyledText) -> Div {
    let half = div()
        .flex_1()
        .min_w_0()
        .px_3()
        .flex()
        .items_start()
        .gap_2()
        .overflow_hidden();
    let Some(cell) = cell else {
        return half.bg(c(theme::SURFACE_SOFT));
    };
    let (bg, fg) = viewmodel::diff_colors(cell.kind);
    half.bg(c(bg))
        .text_color(c(fg))
        .child(
            div()
                .w(px(40.))
                .flex_none()
                .text_color(c(theme::PLACEHOLDER))
                .child(cell.number.map(|n| n.to_string()).unwrap_or_default()),
        )
        .child(
            div()
                .w(px(12.))
                .flex_none()
                .child(viewmodel::diff_sign(cell.kind)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(c(theme::TEXT))
                .child(text(cell)),
        )
}

/// The words that changed, by flat line: only between lines that face each other.
pub fn changed_words(rows: &[SplitRow]) -> HashMap<usize, Range<usize>> {
    let mut words = HashMap::new();
    for row in rows {
        let SplitRow::Pair {
            old: Some(old),
            new: Some(new),
        } = row
        else {
            continue;
        };
        if let Some((before, after)) = review_files::changed_words(&old.text, &new.text) {
            words.insert(old.flat, before);
            words.insert(new.flat, after);
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::{SplitRow, split_rows, unified_starts};
    use honeypot_client::{DiffData, DiffFile, DiffKind, DiffLine};

    fn line(kind: DiffKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_no: old,
            new_no: new,
            text: text.into(),
        }
    }

    fn diff() -> DiffData {
        DiffData {
            files: vec![
                DiffFile {
                    repo: String::new(),
                    path: "a.rs".into(),
                    added: 3,
                    removed: 2,
                    lines: vec![
                        line(DiffKind::Hunk, None, None, "@@ -1,4 +1,5 @@"),
                        line(DiffKind::Context, Some(1), Some(1), "keep"),
                        line(DiffKind::Removed, Some(2), None, "old 1"),
                        line(DiffKind::Removed, Some(3), None, "old 2"),
                        line(DiffKind::Added, None, Some(2), "new 1"),
                        line(DiffKind::Added, None, Some(3), "new 2"),
                        line(DiffKind::Added, None, Some(4), "new 3"),
                        line(DiffKind::Context, Some(4), Some(5), "end"),
                    ],
                },
                DiffFile {
                    repo: String::new(),
                    path: "b.rs".into(),
                    added: 1,
                    removed: 0,
                    lines: vec![line(DiffKind::Added, None, Some(1), "only")],
                },
            ],
        }
    }

    fn numbers(row: &SplitRow) -> (Option<u32>, Option<u32>) {
        match row {
            SplitRow::Pair { old, new } => (
                old.as_ref().and_then(|c| c.number),
                new.as_ref().and_then(|c| c.number),
            ),
            SplitRow::Header(_) => panic!("a header"),
        }
    }

    #[test]
    fn removed_and_added_lines_face_each_other() {
        let (rows, starts) = split_rows(&diff());
        assert_eq!(starts, vec![0, 7]);
        assert_eq!(rows[0], SplitRow::Header(0));
        assert_eq!(rows[1], SplitRow::Header(1));
        assert_eq!(numbers(&rows[2]), (Some(1), Some(1)));
        assert_eq!(numbers(&rows[3]), (Some(2), Some(2)));
        assert_eq!(numbers(&rows[4]), (Some(3), Some(3)));
        // The third addition has no removed line in front of it.
        assert_eq!(numbers(&rows[5]), (None, Some(4)));
        assert_eq!(numbers(&rows[6]), (Some(4), Some(5)));
        assert_eq!(rows[7], SplitRow::Header(9));
        assert_eq!(numbers(&rows[8]), (None, Some(1)));
        assert_eq!(rows.len(), 9);
    }

    #[test]
    fn a_cell_knows_its_line_in_the_flat_diff() {
        let flat = honeypot_view::viewmodel::flatten_diff(&diff());
        let (rows, _) = split_rows(&diff());
        let mut cells = 0;
        for row in &rows {
            if let SplitRow::Pair { old, new } = row {
                for cell in [old, new].into_iter().flatten() {
                    assert_eq!(flat[cell.flat].text, cell.text);
                    cells += 1;
                }
            }
        }
        assert_eq!(cells, 10);
    }

    #[test]
    fn unified_starts_count_the_path_lines() {
        assert_eq!(unified_starts(&diff()), vec![0, 9]);
    }
}
