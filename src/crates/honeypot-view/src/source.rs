//! The lines of a file tab: the whole file, or what the task changed in it.

use honeypot_client::{DiffData, DiffKind, DiffLine};

/// Longest line drawn: a minified file has one line of a megabyte.
const LONGEST: usize = 1_000;

/// A line as it is drawn: no tab character (the fonts have none), not too long.
pub(crate) fn shown(text: &str) -> String {
    let text = text.trim_end_matches('\r');
    let mut out = String::with_capacity(text.len().min(LONGEST));
    for (n, c) in text.chars().enumerate() {
        if n == LONGEST {
            out.push('…');
            break;
        }
        match c {
            '\t' => out.push_str("    "),
            c => out.push(c),
        }
    }
    out
}

/// The lines of the whole file.
pub fn file_lines(text: &str) -> Vec<DiffLine> {
    text.lines()
        .zip(1..)
        .map(|(line, n)| DiffLine {
            kind: DiffKind::Context,
            old_no: None,
            new_no: Some(n),
            text: shown(line),
        })
        .collect()
}

/// The lines of the changes. Between two parts of the file, a `Hunk` line with the function git
/// names, if any.
pub fn changed_lines(diff: &DiffData) -> Vec<DiffLine> {
    let mut lines: Vec<DiffLine> = Vec::new();
    for line in diff.files.iter().flat_map(|file| &file.lines) {
        let text = if line.kind == DiffKind::Hunk {
            // The top of the file needs no separation.
            let start = line.text.split('+').nth(1).unwrap_or("");
            if lines.is_empty() && (start.starts_with("1,") || start.starts_with("1 ")) {
                continue;
            }
            line.text.splitn(3, "@@").nth(2).unwrap_or("").trim()
        } else {
            line.text.as_str()
        };
        lines.push(DiffLine {
            text: shown(text),
            ..line.clone()
        });
    }
    lines
}

/// The place of the longest line: it gives the width of the page.
pub fn widest(lines: &[DiffLine]) -> Option<usize> {
    lines
        .iter()
        .enumerate()
        .max_by_key(|(_, line)| line.text.chars().count())
        .map(|(ix, _)| ix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::DiffFile;

    fn line(kind: DiffKind, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_no: None,
            new_no: None,
            text: text.into(),
        }
    }

    #[test]
    fn a_file_reads_with_its_numbers_and_without_tabs() {
        let lines = file_lines("a\r\n\tb\n\nlongest");
        let texts: Vec<_> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["a", "    b", "", "longest"]);
        assert_eq!(lines[3].new_no, Some(4));
        assert_eq!(widest(&lines), Some(3));
        assert_eq!(widest(&[]), None);
        assert_eq!(file_lines(&"x".repeat(5_000))[0].text.chars().count(), 1001);
    }

    #[test]
    fn only_a_gap_in_the_file_shows_a_separation() {
        let diff = DiffData {
            files: vec![DiffFile {
                repo: String::new(),
                path: "a.rs".into(),
                added: 1,
                removed: 0,
                lines: vec![
                    line(DiffKind::Hunk, "@@ -1,2 +1,3 @@"),
                    line(DiffKind::Added, "x"),
                    line(DiffKind::Hunk, "@@ -40,2 +41,3 @@ fn later() {"),
                ],
            }],
        };
        let lines = changed_lines(&diff);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].text, "fn later() {");
        let far = DiffData {
            files: vec![DiffFile {
                lines: vec![line(DiffKind::Hunk, "@@ -12,2 +12,3 @@")],
                ..diff.files[0].clone()
            }],
        };
        assert_eq!(changed_lines(&far).len(), 1);
    }
}
