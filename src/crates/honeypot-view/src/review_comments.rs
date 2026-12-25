//! The comments the human puts on the changes of a review, on some lines or on a whole file, and
//! the message they become for the agents.

use honeypot_core::{NoteLines, NoteSide, ReviewNote};
use honeypot_i18n::{tr, trf, trn};

use crate::review_places::{Anchor, Changes};

/// How much code of several lines is quoted in the message.
const EXCERPT_LINES: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewComment {
    pub anchor: Anchor,
    /// The text of the lines, quoted for the agents: line numbers move while they work.
    pub code: String,
    pub text: String,
}

impl ReviewComment {
    fn is_on(&self, anchor: &Anchor, code: &str) -> bool {
        &self.anchor == anchor && self.code == code
    }
}

/// The comments not sent yet, one per place at most. A place is the lines and their code: two
/// requests can have changed the same line, one after the other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewComments(Vec<ReviewComment>);

impl ReviewComments {
    /// The comments the service kept.
    pub fn from_notes(notes: &[ReviewNote]) -> Self {
        let comment = |note: &ReviewNote| ReviewComment {
            anchor: Anchor {
                path: note.path.clone(),
                lines: note.lines,
            },
            code: note.code.clone(),
            text: note.text.clone(),
        };
        Self(notes.iter().map(comment).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &ReviewComment> {
        self.0.iter()
    }

    pub fn at(&self, anchor: &Anchor, code: &str) -> Option<&ReviewComment> {
        self.0.iter().find(|comment| comment.is_on(anchor, code))
    }

    /// How many are about this file or its lines.
    pub fn in_file(&self, path: &str) -> usize {
        self.0.iter().filter(|c| c.anchor.path == path).count()
    }

    /// Writes the comment of this place, over the one it had. An empty text removes it.
    pub fn set(&mut self, anchor: Anchor, code: String, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            self.remove(&anchor, &code);
            return;
        }
        if let Some(comment) = self.0.iter_mut().find(|c| c.is_on(&anchor, &code)) {
            text.clone_into(&mut comment.text);
            return;
        }
        self.0.push(ReviewComment {
            anchor,
            code,
            text: text.to_owned(),
        });
    }

    pub fn remove(&mut self, anchor: &Anchor, code: &str) {
        self.0.retain(|comment| !comment.is_on(anchor, code));
    }

    /// Puts them in the order of the changes; those whose line is gone come last.
    pub fn sort(&mut self, changes: &Changes) {
        self.0
            .sort_by_key(|c| changes.line_of(&c.anchor, &c.code).unwrap_or(usize::MAX));
    }

    /// What the service keeps, to show them again at the next review.
    pub fn notes(&self) -> Vec<ReviewNote> {
        let note = |comment: &ReviewComment| ReviewNote {
            path: comment.anchor.path.clone(),
            lines: comment.anchor.lines,
            code: comment.code.clone(),
            text: comment.text.clone(),
        };
        self.0.iter().map(note).collect()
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
            let text = comment.text.replace('\n', "\n  ");
            format!("- {}\n  {text}", place_in_message(comment))
        }));
        parts.join("\n\n")
    }
}

/// `` `a.rs`, line 12 (`code`) ``, or `` `a.rs:12-18` `` with the code under it.
fn place_in_message(comment: &ReviewComment) -> String {
    let path = &comment.anchor.path;
    let Some(lines) = comment.anchor.lines else {
        return format!("`{path}`");
    };
    if lines.start == lines.end {
        let place = format!("`{path}`, {}", line_text(lines));
        let code = comment.code.trim();
        return if code.is_empty() {
            place
        } else {
            format!("{place} ({})", quoted(code))
        };
    }
    let mut place = format!("`{path}:{}-{}`", lines.start, lines.end);
    let version = match lines.side {
        NoteSide::New => None,
        NoteSide::Old => Some("ui.review.comments.of_old"),
        NoteSide::Reviewed => Some("ui.review.comments.of_reviewed"),
    };
    if let Some(version) = version {
        place = format!("{place} ({})", tr(version));
    }
    if comment.code.trim().is_empty() {
        return place;
    }
    let fence = "`".repeat(longest_backticks(&comment.code).max(2) + 1);
    let mut excerpt = format!("{place}\n  {fence}");
    for line in comment.code.lines().take(EXCERPT_LINES) {
        excerpt.push_str(&format!("\n  {line}"));
    }
    if (lines.end - lines.start) as usize >= EXCERPT_LINES {
        excerpt.push_str("\n  …");
    }
    format!("{excerpt}\n  {fence}")
}

fn longest_backticks(code: &str) -> usize {
    code.split(|ch| ch != '`')
        .map(str::len)
        .max()
        .unwrap_or_default()
}

/// Inline Markdown code, also for a text with backticks.
fn quoted(code: &str) -> String {
    let longest = longest_backticks(code);
    if longest == 0 {
        return format!("`{code}`");
    }
    let fence = "`".repeat(longest + 1);
    format!("{fence} {code} {fence}")
}

/// "line 12", "removed line 12", "lines 12 to 18"…
pub(crate) fn line_text(lines: NoteLines) -> String {
    if lines.start == lines.end {
        let key = match lines.side {
            NoteSide::New => "ui.review.comments.line",
            NoteSide::Old => "ui.review.comments.old_line",
            NoteSide::Reviewed => "ui.review.comments.reviewed_line",
        };
        return trf(key, &[("n", lines.start.to_string())]);
    }
    let key = match lines.side {
        NoteSide::New => "ui.review.comments.lines",
        NoteSide::Old => "ui.review.comments.old_lines",
        NoteSide::Reviewed => "ui.review.comments.reviewed_lines",
    };
    trf(
        key,
        &[
            ("start", lines.start.to_string()),
            ("end", lines.end.to_string()),
        ],
    )
}

/// The place in a few words: "tokens.css, line 12".
pub fn place_text(anchor: &Anchor) -> String {
    let name = file_name(&anchor.path);
    match anchor.lines {
        Some(lines) => format!("{name}, {}", line_text(lines)),
        None => name.to_owned(),
    }
}

/// What a click on this place does: "Comment: line 12", "Comment the file tokens.css".
pub fn comment_action(anchor: &Anchor) -> String {
    match anchor.lines {
        Some(lines) => trf("ui.review.comments.add_line", &[("line", line_text(lines))]),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_places::tests::{on, on_file, two_files};

    #[test]
    fn a_place_has_one_comment_and_an_empty_one_goes_away() {
        let mut comments = ReviewComments::default();
        let place = on("src/a.rs", NoteSide::New, 5, 5);
        comments.set(place.clone(), "new".into(), " first ");
        comments.set(place.clone(), "new".into(), "second");
        comments.set(on_file("src/a.rs"), String::new(), "   ");
        assert_eq!((comments.len(), comments.in_file("src/a.rs")), (1, 1));
        assert_eq!(comments.at(&place, "new").unwrap().text, "second");
        comments.set(place, "new".into(), "");
        assert!(comments.is_empty());
    }

    #[test]
    fn two_states_of_a_line_have_their_own_comments() {
        let changes = Changes::all(two_files());
        let mut comments = ReviewComments::default();
        let place = on("src/a.rs", NoteSide::New, 5, 5);
        comments.set(place.clone(), "before".into(), "of request 1");
        comments.set(place.clone(), "  new".into(), "of request 2");
        assert_eq!(comments.len(), 2);
        assert_eq!(comments.at(&place, "before").unwrap().text, "of request 1");
        comments.set(place.clone(), "  new".into(), "changed");
        assert_eq!(comments.at(&place, "before").unwrap().text, "of request 1");
        assert_eq!(comments.at(&place, "  new").unwrap().text, "changed");
        // Only the one of the code on the screen is under its line.
        assert_eq!(changes.line_of(&place, "before"), None);
        assert_eq!(changes.line_of(&place, "  new"), Some(4));
        let both = on("src/a.rs", NoteSide::New, 5, 6);
        assert_eq!(changes.line_of(&both, "  new\n  more"), Some(5));
        assert_eq!(changes.line_of(&both, "  new"), None);
        assert_eq!(changes.line_of(&on_file("src/a.rs"), ""), Some(0));
        // Written on an empty line: a line with words is not that one.
        assert_eq!(changes.line_of(&place, ""), None);
        assert_eq!(changes.find(&place, Some("")), None);
        assert_eq!(changes.find(&place, None), Some(4));
        comments.remove(&place, "before");
        assert_eq!(comments.len(), 1);
    }

    #[test]
    fn the_message_quotes_the_code_in_the_order_of_the_changes() {
        let mut comments = ReviewComments::default();
        assert_eq!(comments.message(" only this "), "only this");
        comments.set(on_file("src/gone.rs"), String::new(), "gone");
        let old = on("src/b.rs", NoteSide::Old, 5, 5);
        comments.set(old.clone(), "  a `b`".into(), "Keep it\nplease");
        let mut changes = two_files();
        changes.files[1].lines[2].text = "  a `b`".into();
        comments.set(on_file("src/a.rs"), String::new(), "Split it");
        comments.sort(&Changes::all(changes));
        let message = comments.message("Hello");
        let title = tr("ui.review.comments.in_message");
        let line = line_text(old.lines.unwrap());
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

    #[test]
    fn several_lines_are_written_as_a_range_with_their_code() {
        let mut comments = ReviewComments::default();
        let new = on("src/a.rs", NoteSide::New, 5, 6);
        comments.set(new.clone(), "  let x = 1;\n  ```".into(), "Name it");
        let message = comments.message("");
        let place = "- `src/a.rs:5-6`\n  ````\n    let x = 1;\n    ```\n  ````\n  Name it";
        assert!(message.ends_with(place), "{message}");
        assert_eq!(comments.notes()[0].lines, new.lines);

        // The rest of a long range is left out; the old version is named.
        let mut long = ReviewComments::default();
        let code = vec!["x"; 30].join("\n");
        long.set(on("src/a.rs", NoteSide::Old, 1, 30), code, "Why?");
        let message = long.message("");
        let of_old = tr("ui.review.comments.of_old");
        assert!(message.contains(&format!("`src/a.rs:1-30` ({of_old})")));
        assert_eq!(message.matches("\n  x").count(), EXCERPT_LINES);
        assert!(message.contains("\n  …\n  ```\n  Why?"));
    }
}
