//! The changes a review shows, and the places in them a comment can be about: a file, a line, or
//! several lines of one version of a file.
//!
//! A place on screen is a "flat" index: a line of `viewmodel::flatten_diff`.

use honeypot_client::{DiffData, DiffFile, DiffKind, DiffLine, RepoSince, ReviewBase};
use honeypot_core::{NoteLines, NoteSide, PlaceLines, PointPlace};

/// How much code a comment quotes.
pub(crate) const QUOTED_LINES: usize = 40;

/// What a comment is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// The path of the file, under the name of its repository when the run has several.
    pub path: String,
    /// `None`: the whole file.
    pub lines: Option<NoteLines>,
}

/// One of the two versions the changes compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    Old,
    New,
}

/// A diff, and what its old side is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    diff: DiffData,
    /// Repositories whose old side is the code of the last review, not the one before the run.
    reviewed: Vec<String>,
}

impl Changes {
    /// All the changes of the run.
    pub fn all(diff: DiffData) -> Self {
        Self {
            diff,
            reviewed: Vec::new(),
        }
    }

    /// The changes since the last review, where its code is still known.
    pub fn since(diff: DiffData, repos: &[RepoSince]) -> Self {
        let known = repos.iter().filter(|r| r.base == ReviewBase::LastReview);
        Self {
            diff,
            reviewed: known.map(|r| r.repo.clone()).collect(),
        }
    }

    pub fn diff(&self) -> &DiffData {
        &self.diff
    }

    /// The side a comment on the old version of this file is on.
    fn old_side(&self, file: &DiffFile) -> NoteSide {
        // The name of the repository is left out of the diff when there is only one.
        let known = if file.repo.is_empty() {
            !self.reviewed.is_empty()
        } else {
            self.reviewed.contains(&file.repo)
        };
        if known {
            NoteSide::Reviewed
        } else {
            NoteSide::Old
        }
    }

    pub(crate) fn side(&self, file: &DiffFile, version: Version) -> NoteSide {
        match version {
            Version::Old => self.old_side(file),
            Version::New => NoteSide::New,
        }
    }

    /// Each file with the flat index of its path line.
    pub(crate) fn files(&self) -> impl Iterator<Item = (usize, &DiffFile)> {
        self.diff.files.iter().scan(0, |next, file| {
            let start = *next;
            *next += 1 + file.lines.len();
            Some((start, file))
        })
    }

    /// The file of a flat line, with the flat index of its path line.
    pub(crate) fn file_at(&self, flat: usize) -> Option<(usize, &DiffFile)> {
        self.files()
            .take_while(|(start, _)| *start <= flat)
            .last()
            .filter(|(start, file)| flat <= start + file.lines.len())
    }

    pub(crate) fn file_of(&self, path: &str) -> Option<(usize, &DiffFile)> {
        self.files().find(|(_, file)| file_path(file) == path)
    }

    pub(crate) fn line(&self, flat: usize) -> Option<&DiffLine> {
        let (start, file) = self.file_at(flat)?;
        file.lines.get(flat.checked_sub(start + 1)?)
    }

    /// What the line `flat` is about, with its code. `None` for a `@@` line.
    pub fn anchor_at(&self, flat: usize) -> Option<(Anchor, String)> {
        let (start, file) = self.file_at(flat)?;
        let anchor = |lines| Anchor {
            path: file_path(file),
            lines,
        };
        if flat == start {
            return Some((anchor(None), String::new()));
        }
        let line = &file.lines[flat - start - 1];
        let version = match line.kind {
            DiffKind::Hunk => return None,
            DiffKind::Removed => Version::Old,
            DiffKind::Added | DiffKind::Context => Version::New,
        };
        let number = number(line, version)?;
        let lines = NoteLines {
            side: self.side(file, version),
            start: number,
            end: number,
        };
        Some((anchor(Some(lines)), line.text.clone()))
    }

    /// The same place for a point: its repository apart from its path. `None` for a whole file.
    pub fn point_place(
        &self,
        anchor: &Anchor,
        excerpt: String,
        revision: Option<String>,
    ) -> Option<PointPlace> {
        let (_, file) = self.file_of(&anchor.path)?;
        let NoteLines { side, start, end } = anchor.lines?;
        Some(PointPlace::Code {
            repo: (!file.repo.is_empty()).then(|| file.repo.clone()),
            path: file.path.clone(),
            revision,
            side,
            lines: PlaceLines { start, end },
            excerpt,
        })
    }

    /// The line the comment on this place is shown under: the last one of its lines, when these
    /// changes have it.
    pub fn flat_line(&self, anchor: &Anchor) -> Option<usize> {
        let (start, file) = self.file_of(&anchor.path)?;
        let Some(lines) = anchor.lines else {
            return Some(start);
        };
        let version = self.version_of(file, lines.side)?;
        let at = file
            .lines
            .iter()
            .position(|line| number(line, version) == Some(lines.end))?;
        Some(start + 1 + at)
    }

    /// The code of these lines, as a comment on them quotes it.
    fn code_of(&self, anchor: &Anchor) -> Option<String> {
        let (_, file) = self.file_of(&anchor.path)?;
        let Some(lines) = anchor.lines else {
            return Some(String::new());
        };
        let version = self.version_of(file, lines.side)?;
        let there = |line: &&DiffLine| {
            number(line, version).is_some_and(|n| (lines.start..=lines.end).contains(&n))
        };
        let code: Vec<&str> = (file.lines.iter().filter(there))
            .map(|line| line.text.as_str())
            .take(QUOTED_LINES)
            .collect();
        Some(code.join("\n"))
    }

    /// Like [`Changes::flat_line`], for a comment written on this code: the same line number of
    /// another state of the file is another place. An empty line is a code like any other.
    pub fn line_of(&self, anchor: &Anchor, code: &str) -> Option<usize> {
        let same = || self.code_of(anchor).is_some_and(|there| there == code);
        (self.flat_line(anchor)).filter(|_| anchor.lines.is_none() || same())
    }

    /// [`Changes::line_of`] for a comment, [`Changes::flat_line`] for a place without its code.
    pub fn find(&self, anchor: &Anchor, code: Option<&str>) -> Option<usize> {
        match code {
            Some(code) => self.line_of(anchor, code),
            None => self.flat_line(anchor),
        }
    }

    /// Whether these lines are drawn on this flat line and side.
    pub fn covers(&self, anchor: &Anchor, flat: usize, version: Version) -> bool {
        let Some((start, file)) = self.file_at(flat) else {
            return false;
        };
        let (Some(lines), Some(line)) = (
            anchor.lines,
            flat.checked_sub(start + 1)
                .and_then(|at| file.lines.get(at)),
        ) else {
            return false;
        };
        self.version_of(file, lines.side) == Some(version)
            && number(line, version).is_some_and(|n| (lines.start..=lines.end).contains(&n))
            && file_path(file) == anchor.path
    }

    /// The version these lines are counted in; `None` when the changes do not show it.
    pub(crate) fn version_of(&self, file: &DiffFile, side: NoteSide) -> Option<Version> {
        if side == NoteSide::New {
            return Some(Version::New);
        }
        (self.old_side(file) == side).then_some(Version::Old)
    }
}

/// The path that names a file without doubt: two repositories may have the same one.
pub fn file_path(file: &DiffFile) -> String {
    if file.repo.is_empty() {
        file.path.clone()
    } else {
        format!("{}/{}", file.repo, file.path)
    }
}

/// Why the file a reviewer names is not found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The changes do not have it.
    Gone,
    /// Several repositories have it, and the reviewer does not say which one.
    Several,
}

/// The name in the changes of the file a reviewer names. They may leave its repository out, or
/// name it from the folder that holds them all.
pub fn named_file(diff: &DiffData, repo: Option<&str>, path: &str) -> Result<String, Lost> {
    // The diff of a run with one repository does not name it.
    let is_in = |file: &DiffFile| repo.is_none_or(|r| file.repo.is_empty() || file.repo == r);
    let is_it = |file: &&DiffFile| is_in(file) && (file.path == path || file_path(file) == path);
    let mut found = diff.files.iter().filter(is_it);
    let first = found.next().ok_or(Lost::Gone)?;
    match found.next() {
        None => Ok(file_path(first)),
        Some(_) => Err(Lost::Several),
    }
}

/// The number of a line in a version of its file; `None` when that version does not have it.
pub fn number(line: &DiffLine, version: Version) -> Option<u32> {
    match version {
        Version::Old => line.old_no,
        Version::New => line.new_no,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::viewmodel::flatten_diff;

    pub(crate) fn line(kind: DiffKind, old: u32, new: u32, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_no: matches!(kind, DiffKind::Context | DiffKind::Removed).then_some(old),
            new_no: matches!(kind, DiffKind::Context | DiffKind::Added).then_some(new),
            text: text.into(),
        }
    }

    pub(crate) fn file(repo: &str, path: &str, lines: Vec<DiffLine>) -> DiffFile {
        let count = |kind| lines.iter().filter(|l| l.kind == kind).count() as u32;
        DiffFile {
            repo: repo.into(),
            path: path.into(),
            added: count(DiffKind::Added),
            removed: count(DiffKind::Removed),
            lines,
        }
    }

    /// Two files with the same change: flat 0 and 9 are the paths.
    pub(crate) fn two_files() -> DiffData {
        let lines = || {
            vec![
                line(DiffKind::Hunk, 0, 0, "@@ -4,4 +4,5 @@"),
                line(DiffKind::Context, 4, 4, "keep"),
                line(DiffKind::Removed, 5, 0, "  old"),
                line(DiffKind::Added, 0, 5, "  new"),
                line(DiffKind::Added, 0, 6, "  more"),
                line(DiffKind::Context, 6, 7, "end"),
                line(DiffKind::Hunk, 0, 0, "@@ -20 +21 @@"),
                line(DiffKind::Context, 20, 21, "far"),
            ]
        };
        DiffData {
            files: vec![file("", "src/a.rs", lines()), file("", "src/b.rs", lines())],
        }
    }

    pub(crate) fn on(path: &str, side: NoteSide, start: u32, end: u32) -> Anchor {
        Anchor {
            path: path.into(),
            lines: Some(NoteLines { side, start, end }),
        }
    }

    pub(crate) fn on_file(path: &str) -> Anchor {
        Anchor {
            path: path.into(),
            lines: None,
        }
    }

    #[test]
    fn a_remark_opens_the_file_of_its_own_repository() {
        let of = |files: &[(&str, &str)]| DiffData {
            files: files.iter().map(|(r, p)| file(r, p, vec![])).collect(),
        };
        let found = |name: &str| Ok(name.to_owned());
        let both = of(&[("api", "src/main.rs"), ("web", "src/main.rs")]);
        let (main, whole) = ("src/main.rs", "web/src/main.rs");
        assert_eq!(named_file(&both, Some("web"), main), found(whole));
        assert_eq!(named_file(&both, None, whole), found(whole));
        assert_eq!(named_file(&both, None, main), Err(Lost::Several));
        // The one it is about left the changes: the other one is not it.
        let web = of(&[("web", main)]);
        assert_eq!(named_file(&web, Some("api"), main), Err(Lost::Gone));
        assert_eq!(named_file(&web, None, main), found(whole));
        // One repository: the diff does not name it.
        assert_eq!(
            named_file(&of(&[("", main)]), Some("web"), main),
            found(main)
        );
    }

    #[test]
    fn a_point_keeps_the_repository_apart_from_the_path() {
        let mut diff = two_files();
        diff.files[1].repo = "web".into();
        let changes = Changes::all(diff);
        let place = |path: &str| {
            let anchor = on(path, NoteSide::New, 5, 6);
            changes.point_place(&anchor, "  new\n  more".into(), None)
        };
        let expected = |repo: Option<&str>, path: &str| {
            Some(PointPlace::Code {
                repo: repo.map(str::to_owned),
                path: path.into(),
                revision: None,
                side: NoteSide::New,
                lines: PlaceLines { start: 5, end: 6 },
                excerpt: "  new\n  more".into(),
            })
        };
        assert_eq!(place("src/a.rs"), expected(None, "src/a.rs"));
        assert_eq!(place("web/src/b.rs"), expected(Some("web"), "src/b.rs"));
        assert_eq!(place("gone.rs"), None);
        let whole = on_file("src/a.rs");
        assert_eq!(changes.point_place(&whole, String::new(), None), None);
    }

    #[test]
    fn every_line_but_the_hunks_can_be_commented_and_found_again() {
        let changes = Changes::all(two_files());
        let flat = flatten_diff(changes.diff());
        for (ix, line) in flat.iter().enumerate() {
            match changes.anchor_at(ix) {
                Some((anchor, code)) => {
                    assert_eq!(changes.flat_line(&anchor), Some(ix));
                    if anchor.lines.is_some() {
                        assert_eq!(code, line.text);
                    }
                }
                None => assert!(line.text.starts_with("@@")),
            }
        }
        assert_eq!(changes.anchor_at(flat.len()), None);
        // The removed line and the one in its place have the same number.
        let place = |ix| changes.anchor_at(ix).unwrap().0;
        assert_eq!(place(12), on("src/b.rs", NoteSide::Old, 5, 5));
        assert_eq!(place(13), on("src/b.rs", NoteSide::New, 5, 5));
        assert_eq!(changes.flat_line(&on_file("src/gone.rs")), None);
    }

    #[test]
    fn several_lines_are_drawn_on_their_side_only() {
        let changes = Changes::all(two_files());
        let covered = |anchor: &Anchor, version| {
            let all = 0..flatten_diff(changes.diff()).len();
            all.filter(|flat| changes.covers(anchor, *flat, version))
                .collect::<Vec<_>>()
        };
        let old = on("src/a.rs", NoteSide::Old, 4, 6);
        assert_eq!(covered(&old, Version::Old), [2, 3, 6]);
        assert!(covered(&old, Version::New).is_empty());
        assert_eq!(changes.flat_line(&old), Some(6));
        let new = on("src/a.rs", NoteSide::New, 5, 7);
        assert_eq!(covered(&new, Version::New), [4, 5, 6]);
        assert_eq!(covered(&on_file("src/a.rs"), Version::New), [0usize; 0]);
    }

    #[test]
    fn the_old_side_is_the_last_review_where_it_is_known() {
        let lines = || vec![line(DiffKind::Removed, 3, 0, "x")];
        let diff = DiffData {
            files: vec![file("web", "a.rs", lines()), file("api", "a.rs", lines())],
        };
        let since = |repo: &str, base| RepoSince {
            repo: repo.into(),
            base,
        };
        let repos = [
            since("web", ReviewBase::LastReview),
            since("api", ReviewBase::Gone),
        ];
        let changes = Changes::since(diff.clone(), &repos);
        let web = on("web/a.rs", NoteSide::Reviewed, 3, 3);
        let api = on("api/a.rs", NoteSide::Old, 3, 3);
        assert_eq!(changes.anchor_at(1).unwrap().0, web);
        assert_eq!(changes.anchor_at(3).unwrap().0, api);
        // A line of the last review has no place among all the changes.
        let all = Changes::all(diff);
        assert_eq!(all.flat_line(&web), None);
        assert_eq!(all.flat_line(&api), Some(3));
    }
}
