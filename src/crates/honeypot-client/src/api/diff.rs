//! Unified diff text read as files and lines.

use super::*;

/// Parses a unified diff (`git diff` output, possibly several repositories) into files and lines.
pub fn parse_diff(text: &str) -> DiffData {
    let mut files: Vec<DiffFile> = Vec::new();
    let (mut old_no, mut new_no) = (0u32, 0u32);
    let mut repo = String::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("# repository: ") {
            name.clone_into(&mut repo);
            continue;
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let path = rest
                .split(" b/")
                .nth(1)
                .unwrap_or(rest.trim_start_matches("a/"))
                .to_owned();
            files.push(DiffFile {
                repo: repo.clone(),
                path,
                added: 0,
                removed: 0,
                lines: Vec::new(),
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        // Inside a hunk, `--- x` is the line `-- x` removed (a comment in SQL).
        let in_header = file.lines.is_empty();
        if in_header && let Some(path) = line.strip_prefix("+++ b/") {
            // Git ends a name that has spaces with a tab.
            file.path = path.trim_end_matches('\t').to_owned();
        } else if (in_header && (line.starts_with("+++ ") || line.starts_with("--- ")))
            || line.starts_with("index ")
            || line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("similarity index")
            || line.starts_with("rename ")
            || line.starts_with("old mode")
            || line.starts_with("new mode")
            || line.starts_with("Binary files")
        {
        } else if line.starts_with("@@") {
            let (old, new) = hunk_starts(line);
            old_no = old;
            new_no = new;
            file.lines.push(DiffLine {
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                text: line.to_owned(),
            });
        } else if let Some(rest) = line.strip_prefix('+') {
            file.added += 1;
            file.lines.push(DiffLine {
                kind: DiffKind::Added,
                old_no: None,
                new_no: Some(new_no),
                text: rest.to_owned(),
            });
            new_no += 1;
        } else if let Some(rest) = line.strip_prefix('-') {
            file.removed += 1;
            file.lines.push(DiffLine {
                kind: DiffKind::Removed,
                old_no: Some(old_no),
                new_no: None,
                text: rest.to_owned(),
            });
            old_no += 1;
        } else if line.starts_with('\\') {
            // "\ No newline at end of file"
        } else {
            let rest = line.strip_prefix(' ').unwrap_or(line);
            file.lines.push(DiffLine {
                kind: DiffKind::Context,
                old_no: Some(old_no),
                new_no: Some(new_no),
                text: rest.to_owned(),
            });
            old_no += 1;
            new_no += 1;
        }
    }
    DiffData { files }
}

/// `@@ -12,5 +12,7 @@` -> (12, 12).
fn hunk_starts(line: &str) -> (u32, u32) {
    let mut old = 1;
    let mut new = 1;
    for part in line.split_whitespace() {
        let number = |p: &str| p.split(',').next().and_then(|n| n.parse::<u32>().ok());
        if let Some(rest) = part.strip_prefix('-') {
            old = number(rest).unwrap_or(old);
        } else if let Some(rest) = part.strip_prefix('+') {
            new = number(rest).unwrap_or(new);
        }
    }
    (old, new)
}

pub fn diff_stats(diff: &DiffData) -> DiffStats {
    DiffStats {
        files: diff.files.len() as u32,
        added: diff.files.iter().map(|f| f.added).sum(),
        removed: diff.files.iter().map(|f| f.removed).sum(),
    }
}
