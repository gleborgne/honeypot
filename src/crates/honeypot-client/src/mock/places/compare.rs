//! The difference between two versions of a demo file, as git would print it.

use super::tree::Body;
use crate::{DiffData, api};

/// Lines shown around a change.
const AROUND: usize = 3;

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Both,
    Old,
    New,
}

/// The lines of both versions in order, each with the version that holds it. The files of the
/// demo are short: the table of the longest common part stays small.
fn align<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(Side, &'a str)> {
    let mut common = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut lines = Vec::new();
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            lines.push((Side::Both, old[i]));
            (i, j) = (i + 1, j + 1);
        } else if j == new.len() || (i < old.len() && common[i + 1][j] >= common[i][j + 1]) {
            lines.push((Side::Old, old[i]));
            i += 1;
        } else {
            lines.push((Side::New, new[j]));
            j += 1;
        }
    }
    lines
}

fn lines(body: Option<&Body>) -> Vec<&'static str> {
    match body {
        Some(Body::Text(text)) => text.lines().collect(),
        _ => Vec::new(),
    }
}

/// `(added, removed)` lines.
pub(super) fn counts(old: Option<&Body>, new: Option<&Body>) -> (u32, u32) {
    let lines = align(&lines(old), &lines(new));
    let count = |side| lines.iter().filter(|(s, _)| *s == side).count() as u32;
    (count(Side::New), count(Side::Old))
}

pub(super) fn diff(path: &str, old: Option<&Body>, new: Option<&Body>) -> DiffData {
    if old == new {
        return DiffData { files: Vec::new() };
    }
    let lines = align(&lines(old), &lines(new));
    let mut text = format!("diff --git a/{path} b/{path}\n");
    let near = |at: usize| {
        let from = at.saturating_sub(AROUND);
        lines[from..lines.len().min(at + AROUND + 1)]
            .iter()
            .any(|(side, _)| *side != Side::Both)
    };
    let (mut old_no, mut new_no, mut inside) = (1, 1, false);
    for (at, (side, line)) in lines.iter().enumerate() {
        let shown = near(at);
        if shown && !inside {
            text.push_str(&format!("@@ -{old_no} +{new_no} @@\n"));
        }
        inside = shown;
        let mark = match side {
            Side::Both => ' ',
            Side::Old => '-',
            Side::New => '+',
        };
        if shown {
            text.push_str(&format!("{mark}{line}\n"));
        }
        old_no += u32::from(*side != Side::New);
        new_no += u32::from(*side != Side::Old);
    }
    api::parse_diff(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiffKind;

    #[test]
    fn far_changes_make_two_hunks_with_their_line_numbers() {
        let old = Body::Text("a\n1\n2\n3\n4\n5\n6\n7\nz\n");
        let new = Body::Text("A\n1\n2\n3\n4\n5\n6\n7\nz\nend\n");
        let diff = diff("f.txt", Some(&old), Some(&new));
        let file = &diff.files[0];
        assert_eq!((file.added, file.removed), (2, 1));
        assert_eq!(counts(Some(&old), Some(&new)), (2, 1));
        let hunks = file.lines.iter().filter(|l| l.kind == DiffKind::Hunk);
        assert_eq!(hunks.count(), 2);
        assert_eq!(file.lines.last().unwrap().new_no, Some(10));
    }

    #[test]
    fn a_new_file_is_all_added() {
        let new = Body::Text("a\nb\n");
        assert_eq!(counts(None, Some(&new)), (2, 0));
        assert!(diff("f", Some(&new), Some(&new)).files.is_empty());
    }
}
