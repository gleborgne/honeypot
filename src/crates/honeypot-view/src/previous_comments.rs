//! The comments of the last review, next to what answers them: where each one is now, and whether
//! its lines changed since.

use honeypot_client::{DiffFile, DiffKind, DiffLine, LastReview, ReviewBase};
use honeypot_core::{NoteLines, NoteSide, ReviewNote};
use honeypot_i18n::tr;

use crate::review_places::{Anchor, Changes, Version, number};

/// What became of the lines of a comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    Changed,
    /// The file changed, not these lines.
    Elsewhere,
    Same,
    /// The changes no longer have the file.
    Gone,
    /// The code of that review is not known any more.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousComment {
    /// Where it was, numbered as it was then.
    pub anchor: Anchor,
    pub text: String,
    pub since: Since,
    /// The flat line it is shown under, among all the changes.
    pub in_all: Option<usize>,
    /// The same, among the changes since that review.
    pub in_since: Option<usize>,
}

/// What became of its lines, in a few words.
pub fn since_text(comment: &PreviousComment) -> String {
    tr(match comment.since {
        Since::Changed if comment.anchor.lines.is_none() => "ui.review.previous.changed_file",
        Since::Changed => "ui.review.previous.changed",
        Since::Elsewhere => "ui.review.previous.elsewhere",
        Since::Same => "ui.review.previous.same",
        Since::Gone => "ui.review.previous.gone",
        Since::Unknown => "ui.review.previous.unknown",
    })
}

pub fn previous_comments(
    last: &LastReview,
    all: &Changes,
    since: &Changes,
) -> Vec<PreviousComment> {
    let notes = last.comments.iter();
    notes
        .map(|note| {
            let anchor = Anchor {
                path: note.path.clone(),
                lines: note.lines,
            };
            let (state, in_all, in_since) = if is_known(last, note, all, since) {
                follow(note, &anchor, all, since)
            } else {
                (Since::Unknown, by_code(note, all), by_code(note, since))
            };
            PreviousComment {
                anchor,
                text: note.text.clone(),
                since: state,
                in_all,
                in_since,
            }
        })
        .collect()
}

/// Whether the code the comment was written on is still known.
fn is_known(last: &LastReview, note: &ReviewNote, all: &Changes, since: &Changes) -> bool {
    let is_known = |repo: &str| {
        let mut of_repo = last
            .repos
            .iter()
            .filter(|r| repo.is_empty() || r.repo == repo);
        of_repo.any(|r| r.base == ReviewBase::LastReview)
    };
    match since
        .file_of(&note.path)
        .or_else(|| all.file_of(&note.path))
    {
        Some((_, file)) => is_known(&file.repo),
        None => {
            let named = |r: &&honeypot_client::RepoSince| {
                let rest = note.path.strip_prefix(r.repo.as_str());
                rest.is_some_and(|rest| rest.starts_with('/'))
            };
            let repo = last
                .repos
                .iter()
                .find(named)
                .filter(|_| last.repos.len() > 1);
            is_known(repo.map_or("", |r| r.repo.as_str()))
        }
    }
}

type Place = (Since, Option<usize>, Option<usize>);

fn follow(note: &ReviewNote, anchor: &Anchor, all: &Changes, since: &Changes) -> Place {
    let new = since.file_of(&note.path);
    let now = all.file_of(&note.path);
    let elsewhere = match (new, now) {
        (Some(_), _) => Since::Elsewhere,
        (None, Some(_)) => Since::Same,
        (None, None) => return (Since::Gone, None, None),
    };
    let header = now.map(|(start, _)| start);
    let Some(lines) = note.lines else {
        let state = if new.is_some() {
            Since::Changed
        } else {
            Since::Same
        };
        return (state, header, new.map(|(start, _)| start));
    };
    if lines.side != NoteSide::New {
        // Lines of an older version: they are only among all the changes, when they still are.
        return (elsewhere, all.flat_line(anchor), None);
    }
    let Some((start, file)) = new else {
        return (elsewhere, all.flat_line(anchor).or(header), None);
    };
    let moved = follow_lines(file, lines);
    let place = Anchor {
        lines: Some(NoteLines {
            side: NoteSide::New,
            start: moved.end,
            end: moved.end,
        }),
        ..anchor.clone()
    };
    let state = if moved.changed {
        Since::Changed
    } else {
        elsewhere
    };
    (
        state,
        all.flat_line(&place).or(header),
        moved.at.map(|at| start + 1 + at),
    )
}

struct Moved {
    changed: bool,
    /// The line that has the place of the last one now.
    end: u32,
    /// The line of the diff to show the comment under.
    at: Option<usize>,
}

/// Follows lines of the old version of `file` through its changes.
fn follow_lines(file: &DiffFile, lines: NoteLines) -> Moved {
    let mut moved = Moved {
        changed: false,
        end: lines.end,
        at: None,
    };
    // How far the lines after the changes read so far moved.
    let mut shift = 0i64;
    // The last line of each version read in this part.
    let (mut old, mut new) = (0, 0);
    let mut ix = 0;
    while ix < file.lines.len() {
        let line = &file.lines[ix];
        match line.kind {
            DiffKind::Hunk => (old, new) = (0, 0),
            DiffKind::Context => {
                let (at, now) = (line.old_no.unwrap_or(old), line.new_no.unwrap_or(new));
                (old, new) = (at, now);
                if at > lines.end {
                    break;
                }
                shift = i64::from(now) - i64::from(at);
                if at == lines.end {
                    (moved.at, moved.end) = (Some(ix), now);
                }
            }
            DiffKind::Removed | DiffKind::Added => {
                let is_change =
                    |l: &&DiffLine| matches!(l.kind, DiffKind::Removed | DiffKind::Added);
                let block: Vec<&DiffLine> = file.lines[ix..].iter().take_while(is_change).collect();
                let removed: Vec<u32> = block
                    .iter()
                    .filter_map(|l| number(l, Version::Old))
                    .collect();
                let added = block
                    .iter()
                    .filter_map(|l| number(l, Version::New))
                    .next_back();
                // Lines only added sit after the last one read, or before the first of a file.
                let first = removed.first().copied().unwrap_or(old + 1);
                let last = removed.last().copied().unwrap_or(old);
                let touches = if removed.is_empty() {
                    // Between two lines of the comment.
                    old >= lines.start && old < lines.end
                } else {
                    first <= lines.end && last >= lines.start
                };
                if first > lines.end && !touches {
                    break;
                }
                new = added.unwrap_or(new);
                old = last.max(old);
                ix += block.len();
                shift = i64::from(new) - i64::from(old);
                if touches {
                    moved.changed = true;
                    moved.at = Some(ix - 1);
                    moved.end = new.max(1);
                }
                continue;
            }
        }
        ix += 1;
    }
    // Lines out of the diff, or after a change inside the comment.
    if moved.at.is_none() || (moved.changed && old < lines.end) {
        moved.end = u32::try_from(i64::from(lines.end) + shift).unwrap_or(1);
    }
    moved
}

/// Without the code of the last review, the comment goes where its first line of code still is.
fn by_code(note: &ReviewNote, changes: &Changes) -> Option<usize> {
    let (start, file) = changes.file_of(&note.path)?;
    let code = note.code.lines().map(str::trim).find(|l| !l.is_empty());
    let wanted = |line: &DiffLine| {
        line.kind != DiffKind::Hunk && code.is_some_and(|code| line.text.trim() == code)
    };
    let found = file.lines.iter().position(wanted);
    Some(found.map_or(start, |at| start + 1 + at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_places::tests::{file, line};
    use honeypot_client::{DiffData, RepoSince};

    use DiffKind::{Added, Context, Hunk, Removed};

    fn note(path: &str, lines: Option<(NoteSide, u32, u32)>) -> ReviewNote {
        ReviewNote {
            path: path.into(),
            lines: lines.map(|(side, start, end)| NoteLines { side, start, end }),
            code: "  \n two".into(),
            text: "Why?".into(),
        }
    }

    /// Before the run: one, two, three. At the last review `new` was added after `one`, then
    /// `two` became `deux` and a line was added on top.
    fn all() -> Changes {
        Changes::all(DiffData {
            files: vec![
                file(
                    "",
                    "a.rs",
                    vec![
                        line(Hunk, 0, 0, "@@ -1,3 +1,5 @@"),
                        line(Added, 0, 1, "top"),
                        line(Context, 1, 2, "one"),
                        line(Removed, 2, 0, "two"),
                        line(Added, 0, 3, "new"),
                        line(Added, 0, 4, "deux"),
                        line(Context, 3, 5, "three"),
                    ],
                ),
                file("", "same.rs", vec![line(Added, 0, 1, "x")]),
            ],
        })
    }

    fn since() -> DiffData {
        DiffData {
            files: vec![file(
                "",
                "a.rs",
                vec![
                    line(Hunk, 0, 0, "@@ -1,4 +1,5 @@"),
                    line(Added, 0, 1, "top"),
                    line(Context, 1, 2, "one"),
                    line(Context, 2, 3, "new"),
                    line(Removed, 3, 0, "two"),
                    line(Added, 0, 4, "deux"),
                    line(Context, 4, 5, "three"),
                ],
            )],
        }
    }

    fn follow_all(base: ReviewBase, notes: Vec<ReviewNote>) -> Vec<Place> {
        let last = LastReview {
            at: jiff::Timestamp::UNIX_EPOCH,
            message: None,
            comments: notes,
            repos: vec![RepoSince {
                repo: "web".into(),
                base,
            }],
            diff: since(),
        };
        let since = Changes::since(last.diff.clone(), &last.repos);
        let found = previous_comments(&last, &all(), &since);
        found
            .into_iter()
            .map(|c| (c.since, c.in_all, c.in_since))
            .collect()
    }

    #[test]
    fn a_comment_is_shown_next_to_what_answers_it() {
        use NoteSide::{New, Old, Reviewed};
        let places = follow_all(
            ReviewBase::LastReview,
            vec![
                note("a.rs", Some((New, 3, 3))),
                note("a.rs", Some((New, 2, 4))),
                note("a.rs", Some((New, 2, 2))),
                note("a.rs", Some((New, 90, 91))),
                note("a.rs", None),
                note("a.rs", Some((Old, 2, 2))),
                note("a.rs", Some((Reviewed, 2, 2))),
                note("same.rs", Some((New, 1, 1))),
                note("same.rs", None),
                note("gone.rs", Some((New, 1, 1))),
            ],
        );
        let expected = [
            (Since::Changed, Some(6), Some(6)),
            (Since::Changed, Some(7), Some(7)),
            (Since::Elsewhere, Some(5), Some(4)),
            // Out of the lines both diffs show: on the name of the file.
            (Since::Elsewhere, Some(0), None),
            (Since::Changed, Some(0), Some(0)),
            (Since::Elsewhere, Some(4), None),
            (Since::Elsewhere, None, None),
            (Since::Same, Some(9), None),
            (Since::Same, Some(8), None),
            (Since::Gone, None, None),
        ];
        assert_eq!(places, expected);
    }

    #[test]
    fn without_the_code_of_that_review_the_text_finds_the_place() {
        let notes = vec![
            note("a.rs", Some((NoteSide::New, 40, 40))),
            note("same.rs", None),
            note("gone.rs", None),
        ];
        assert_eq!(
            follow_all(ReviewBase::Rewritten, notes),
            [
                (Since::Unknown, Some(4), Some(5)),
                (Since::Unknown, Some(8), None),
                (Since::Unknown, None, None),
            ]
        );
    }

    #[test]
    fn lines_added_inside_or_removed_are_changes() {
        let lines = |start, end| NoteLines {
            side: NoteSide::New,
            start,
            end,
        };
        let added = file(
            "",
            "a.rs",
            vec![
                line(Hunk, 0, 0, "@@"),
                line(Context, 5, 5, "a"),
                line(Added, 0, 6, "b"),
                line(Context, 6, 7, "c"),
            ],
        );
        let inside = follow_lines(&added, lines(5, 6));
        assert_eq!((inside.changed, inside.end, inside.at), (true, 7, Some(3)));
        let before = follow_lines(&added, lines(6, 6));
        assert_eq!((before.changed, before.end), (false, 7));
        let far = follow_lines(&added, lines(30, 32));
        assert_eq!((far.changed, far.end, far.at), (false, 33, None));
        let removed = file(
            "",
            "a.rs",
            vec![
                line(Hunk, 0, 0, "@@"),
                line(Context, 5, 5, "a"),
                line(Removed, 6, 0, "b"),
                line(Context, 7, 6, "c"),
            ],
        );
        let gone = follow_lines(&removed, lines(6, 6));
        assert_eq!((gone.changed, gone.end, gone.at), (true, 5, Some(2)));
    }
}
