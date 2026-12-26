//! What an edit changed, worked out from the text before and the text after: the tool calls of an
//! agent carry both, not a diff.

use honeypot_client::{DiffKind, DiffLine};

use crate::alignment::{Change, align};
use crate::source;

/// Unchanged lines kept around a change.
const AROUND: usize = 3;

/// The lines of an edit, without the ones far from a change. Places in the file are unknown.
pub(super) fn edit_lines(before: &str, after: &str) -> Vec<DiffLine> {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut lines = Vec::new();
    let mut push = |kind, text: &str| {
        lines.push(DiffLine {
            kind,
            old_no: None,
            new_no: None,
            text: source::shown(text),
        });
    };
    for text in &old[start.saturating_sub(AROUND)..start] {
        push(DiffKind::Context, text);
    }
    for (change, text) in align(&old[start..old.len() - end], &new[start..new.len() - end]) {
        let kind = match change {
            Change::Same => DiffKind::Context,
            Change::Removed => DiffKind::Removed,
            Change::Added => DiffKind::Added,
        };
        push(kind, text);
    }
    for text in old[old.len() - end..].iter().take(AROUND) {
        push(DiffKind::Context, text);
    }
    lines
}

/// `(added, removed)`.
pub(super) fn counts(lines: &[DiffLine]) -> (u32, u32) {
    let of = |kind: DiffKind| lines.iter().filter(|l| l.kind == kind).count() as u32;
    (of(DiffKind::Added), of(DiffKind::Removed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(before: &str, after: &str) -> Vec<String> {
        edit_lines(before, after)
            .iter()
            .map(|l| {
                let sign = match l.kind {
                    DiffKind::Added => '+',
                    DiffKind::Removed => '-',
                    _ => ' ',
                };
                format!("{sign}{}", l.text)
            })
            .collect()
    }

    #[test]
    fn an_edit_shows_what_changed_and_a_few_lines_around() {
        assert_eq!(
            drawn("1\n2\n3\n4\nold\n5\n6\n7\n8", "1\n2\n3\n4\nnew\n5\n6\n7\n8"),
            [" 2", " 3", " 4", "-old", "+new", " 5", " 6", " 7"]
        );
        assert_eq!(drawn("a\nb\nc", "x\nb\ny"), ["-a", "+x", " b", "-c", "+y"]);
        assert_eq!(drawn("", "a\nb"), ["+a", "+b"]);
        assert!(drawn("same", "same").iter().all(|l| l.starts_with(' ')));
    }

    #[test]
    fn repeated_lines_are_not_counted_twice() {
        assert_eq!(drawn("a\na", "a\na\na"), [" a", " a", "+a"]);
        assert_eq!(counts(&edit_lines("a\na\na", "a")), (0, 2));
    }

    #[test]
    fn a_huge_edit_still_answers() {
        let text = |c: char| format!("{c}\n").repeat(3_000);
        assert_eq!(counts(&edit_lines(&text('a'), &text('b'))), (3_000, 3_000));
    }
}
