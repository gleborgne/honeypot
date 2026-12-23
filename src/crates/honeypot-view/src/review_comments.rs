//! The comments the human puts on the changes of a review, on a line or on a whole file, and the
//! message they become for the agents.

use honeypot_client::{DiffData, DiffFile, DiffKind, DiffLine};
use honeypot_i18n::{tr, trf, trn};

/// The version of the file a line number counts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// Before the changes: the line was removed.
    Old,
    New,
}

/// What a comment is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub path: String,
    /// `None`: the whole file.
    pub line: Option<(Version, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewComment {
    pub anchor: Anchor,
    /// The text of the line, quoted for the agents: line numbers move while they work.
    pub code: String,
    pub text: String,
}

/// The comments not sent yet, one per line or file at most.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewComments(Vec<ReviewComment>);

impl ReviewComments {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &ReviewComment> {
        self.0.iter()
    }

    pub fn at(&self, anchor: &Anchor) -> Option<&ReviewComment> {
        self.0.iter().find(|comment| &comment.anchor == anchor)
    }

    /// How many are about this file or its lines.
    pub fn in_file(&self, path: &str) -> usize {
        self.0.iter().filter(|c| c.anchor.path == path).count()
    }

    /// Writes the comment of this place, over the one it had. An empty text removes it.
    pub fn set(&mut self, anchor: Anchor, code: String, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            self.remove(&anchor);
            return;
        }
        if let Some(comment) = self.0.iter_mut().find(|c| c.anchor == anchor) {
            text.clone_into(&mut comment.text);
            return;
        }
        self.0.push(ReviewComment {
            anchor,
            code,
            text: text.to_owned(),
        });
    }

    pub fn remove(&mut self, anchor: &Anchor) {
        self.0.retain(|comment| &comment.anchor != anchor);
    }

    /// Puts them in the order of the changes; those whose line is gone come last.
    pub fn sort(&mut self, diff: &DiffData) {
        self.0
            .sort_by_key(|c| flat_line(diff, &c.anchor).unwrap_or(usize::MAX));
    }

    /// The message for the agents: what the human wrote, then the comments.
    pub fn message(&self, text: &str) -> String {
        let text = text.trim();
        if self.is_empty() {
            return text.to_owned();
        }
        let mut parts = Vec::new();
        if !text.is_empty() {
            parts.push(text.to_owned());
        }
        parts.push(tr("ui.review.comments.in_message"));
        parts.extend(self.0.iter().map(|comment| {
            let mut place = format!("`{}`", comment.anchor.path);
            if let Some(line) = line_text(&comment.anchor) {
                place = format!("{place}, {line}");
            }
            let code = comment.code.trim();
            if !code.is_empty() {
                place = format!("{place} ({})", quoted(code));
            }
            let text = comment.text.replace('\n', "\n  ");
            format!("- {place}\n  {text}")
        }));
        parts.join("\n\n")
    }
}

/// Inline Markdown code, also for a text with backticks.
fn quoted(code: &str) -> String {
    let longest = code
        .split(|ch| ch != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    if longest == 0 {
        return format!("`{code}`");
    }
    let fence = "`".repeat(longest + 1);
    format!("{fence} {code} {fence}")
}

/// "line 12", "removed line 12"; `None` for a whole file.
fn line_text(anchor: &Anchor) -> Option<String> {
    let (version, number) = anchor.line?;
    let key = match version {
        Version::Old => "ui.review.comments.old_line",
        Version::New => "ui.review.comments.line",
    };
    Some(trf(key, &[("n", number.to_string())]))
}

/// The place in a few words: "tokens.css, line 12".
pub fn place_text(anchor: &Anchor) -> String {
    let name = file_name(&anchor.path);
    match line_text(anchor) {
        Some(line) => format!("{name}, {line}"),
        None => name.to_owned(),
    }
}

/// What a click on this place does: "Comment: line 12", "Comment the file tokens.css".
pub fn comment_action(anchor: &Anchor) -> String {
    match line_text(anchor) {
        Some(line) => trf("ui.review.comments.add_line", &[("line", line)]),
        None => trf(
            "ui.review.comments.add_file",
            &[("file", file_name(&anchor.path).to_owned())],
        ),
    }
}

/// "2 comments go with your message."
pub fn sent_with_text(count: usize) -> String {
    trn("ui.review.comments.sent_with", count)
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn line_place(line: &DiffLine) -> Option<(Version, u32)> {
    match line.kind {
        DiffKind::Hunk => None,
        DiffKind::Removed => line.old_no.map(|n| (Version::Old, n)),
        DiffKind::Added | DiffKind::Context => line.new_no.map(|n| (Version::New, n)),
    }
}

/// Each file with the index of its path line in `viewmodel::flatten_diff`.
fn files(diff: &DiffData) -> impl Iterator<Item = (usize, &DiffFile)> {
    diff.files.iter().scan(0, |next, file| {
        let start = *next;
        *next += 1 + file.lines.len();
        Some((start, file))
    })
}

/// What the line `flat` of `viewmodel::flatten_diff` is about, with its code. `None` for a `@@`
/// line.
pub fn anchor_at(diff: &DiffData, flat: usize) -> Option<(Anchor, String)> {
    let (start, file) = files(diff)
        .take_while(|(start, _)| *start <= flat)
        .last()
        .filter(|(start, file)| flat <= start + file.lines.len())?;
    let anchor = |line| Anchor {
        path: file.path.clone(),
        line,
    };
    if flat == start {
        return Some((anchor(None), String::new()));
    }
    let line = &file.lines[flat - start - 1];
    Some((anchor(Some(line_place(line)?)), line.text.clone()))
}

/// The line of `viewmodel::flatten_diff` this place is on, when the changes still have it.
pub fn flat_line(diff: &DiffData, anchor: &Anchor) -> Option<usize> {
    let (start, file) = files(diff).find(|(_, file)| file.path == anchor.path)?;
    if anchor.line.is_none() {
        return Some(start);
    }
    let at = file
        .lines
        .iter()
        .position(|line| line_place(line) == anchor.line)?;
    Some(start + 1 + at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewmodel::flatten_diff;

    fn line(kind: DiffKind, old_no: Option<u32>, new_no: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_no,
            new_no,
            text: text.into(),
        }
    }

    fn diff() -> DiffData {
        let file = |path: &str| DiffFile {
            path: path.into(),
            added: 1,
            removed: 1,
            lines: vec![
                line(DiffKind::Hunk, None, None, "@@ -4,2 +4,2 @@"),
                line(DiffKind::Context, Some(4), Some(4), "keep"),
                line(DiffKind::Removed, Some(5), None, "  old"),
                line(DiffKind::Added, None, Some(5), "  new"),
            ],
        };
        DiffData {
            files: vec![file("src/a.rs"), file("src/b.rs")],
        }
    }

    fn on(path: &str, line: Option<(Version, u32)>) -> Anchor {
        Anchor {
            path: path.into(),
            line,
        }
    }

    #[test]
    fn every_line_but_the_hunks_can_be_commented_and_found_again() {
        let diff = diff();
        let flat = flatten_diff(&diff);
        for (ix, line) in flat.iter().enumerate() {
            match anchor_at(&diff, ix) {
                Some((anchor, code)) => {
                    assert_eq!(flat_line(&diff, &anchor), Some(ix));
                    if anchor.line.is_some() {
                        assert_eq!(code, line.text);
                    }
                }
                None => assert!(line.text.starts_with("@@")),
            }
        }
        assert_eq!(anchor_at(&diff, flat.len()), None);
        // The removed line and the one in its place have the same number.
        let place = |ix| anchor_at(&diff, ix).unwrap().0;
        assert_eq!(place(8), on("src/b.rs", Some((Version::Old, 5))));
        assert_eq!(place(9), on("src/b.rs", Some((Version::New, 5))));
        assert_eq!(flat_line(&diff, &on("src/gone.rs", None)), None);
    }

    #[test]
    fn a_place_has_one_comment_and_an_empty_one_goes_away() {
        let mut comments = ReviewComments::default();
        let place = on("src/a.rs", Some((Version::New, 5)));
        comments.set(place.clone(), "new".into(), " first ");
        comments.set(place.clone(), "new".into(), "second");
        comments.set(on("src/a.rs", None), String::new(), "   ");
        assert_eq!((comments.len(), comments.in_file("src/a.rs")), (1, 1));
        assert_eq!(comments.at(&place).unwrap().text, "second");
        comments.set(place, "new".into(), "");
        assert!(comments.is_empty());
    }

    #[test]
    fn the_message_quotes_the_code_in_the_order_of_the_changes() {
        let mut comments = ReviewComments::default();
        assert_eq!(comments.message(" only this "), "only this");
        comments.set(on("src/gone.rs", None), String::new(), "gone");
        let old = on("src/b.rs", Some((Version::Old, 5)));
        comments.set(old.clone(), "  a `b`".into(), "Keep it\nplease");
        comments.set(on("src/a.rs", None), String::new(), "Split it");
        comments.sort(&diff());
        let message = comments.message("Hello");
        let title = tr("ui.review.comments.in_message");
        let line = line_text(&old).unwrap();
        assert_eq!(
            message,
            format!(
                "Hello\n\n{title}\n\n- `src/a.rs`\n  Split it\n\n\
                 - `src/b.rs`, {line} (`` a `b` ``)\n  Keep it\n  please\n\n\
                 - `src/gone.rs`\n  gone"
            )
        );
        assert!(comments.message("").starts_with(&title));
    }
}
