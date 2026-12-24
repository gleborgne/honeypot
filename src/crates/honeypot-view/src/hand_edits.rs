//! What was changed by hand while a review or a question waited, in words and rows: shown in the
//! review and before an answer goes.

use honeypot_client::{Answer, AnswerRequest, ClientError, ReviewCode};
use honeypot_core::{FileChange, HandCommit, RepoEdits};
use honeypot_i18n::{tr, trf, trn};

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditRow {
    /// The name of a repository, when the run has several.
    Repo(String),
    File {
        path: String,
        /// Its name before.
        from: Option<String>,
        change: FileChange,
        added: u32,
        removed: u32,
    },
    Commit(HandCommit),
    /// What cannot be listed.
    Note(String),
}

pub fn edit_rows(edits: &[RepoEdits]) -> Vec<EditRow> {
    let mut rows = Vec::new();
    for repo in edits {
        if edits.len() > 1 {
            rows.push(EditRow::Repo(repo.repo.clone()));
        }
        if repo.unknown {
            rows.push(EditRow::Note(tr("ui.review.edits.unknown")));
        }
        if repo.rewritten {
            rows.push(EditRow::Note(tr("ui.review.edits.rewritten")));
        }
        rows.extend(repo.files.iter().map(|file| EditRow::File {
            path: file.path.clone(),
            from: file.from.clone(),
            change: file.change,
            added: file.added,
            removed: file.removed,
        }));
        if repo.more_files > 0 {
            let more = trn("ui.review.edits.more_files", repo.more_files as usize);
            rows.push(EditRow::Note(more));
        }
        rows.extend(repo.commits.iter().cloned().map(EditRow::Commit));
        if repo.more_commits > 0 {
            let more = trn("ui.review.edits.more_commits", repo.more_commits as usize);
            rows.push(EditRow::Note(more));
        }
    }
    rows
}

/// "4 files changed by hand, 1 commit".
pub fn edits_title(edits: &[RepoEdits]) -> String {
    let files: u32 = edits.iter().map(RepoEdits::file_count).sum();
    let commits: u32 = edits.iter().map(RepoEdits::commit_count).sum();
    let files_text = trn("ui.review.edits.files", files as usize);
    let commits_text = trn("ui.review.edits.commits", commits as usize);
    match (files, commits) {
        (0, 0) => tr("ui.review.edits.branch"),
        (_, 0) => files_text,
        (0, _) => commits_text,
        _ => trf(
            "ui.review.edits.both",
            &[("files", files_text), ("commits", commits_text)],
        ),
    }
}

pub fn change_name(change: FileChange) -> String {
    tr(match change {
        FileChange::Added => "ui.review.edits.added",
        FileChange::Modified => "ui.review.edits.modified",
        FileChange::Deleted => "ui.review.edits.deleted",
        FileChange::Renamed => "ui.review.edits.renamed",
    })
}

/// The edits an answer is about. `corrections`: it asks for some, and may take out of the code
/// what was changed by hand before the review opened again.
pub fn concerned(code: &ReviewCode, corrections: bool) -> &[RepoEdits] {
    if corrections && !code.leaves_code.is_empty() {
        &code.leaves_code
    } else {
        &code.hand_edits
    }
}

/// What happens to the edits of [`concerned`], one sentence each.
pub fn what_happens(code: &ReviewCode, corrections: bool) -> Vec<String> {
    let mut sentences = Vec::new();
    if concerned(code, corrections).is_empty() {
        return sentences;
    }
    sentences.push(tr(if corrections && !code.leaves_code.is_empty() {
        "ui.review.edits.put_aside"
    } else {
        "ui.review.edits.kept"
    }));
    if code.shared {
        sentences.push(tr("ui.review.edits.shared"));
    }
    sentences
}

/// The code the human last looked at in a review: an answer goes with it, and waits when the code
/// is not the same any more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LastLook(Option<String>);

impl LastLook {
    /// The review is read again: what the human saw first stays, until they look again.
    pub fn keep(&mut self, code: &ReviewCode) {
        if self.0.is_none() {
            self.take(code);
        }
    }

    pub fn take(&mut self, code: &ReviewCode) {
        self.0.clone_from(&code.revision);
    }

    /// The code changed since.
    pub fn is_old(&self, code: &ReviewCode) -> bool {
        self.0.is_some() && code.revision.is_some() && self.0 != code.revision
    }

    pub fn revision(&self) -> Option<String> {
        self.0.clone()
    }
}

/// The service held an answer back: the human did not see the code as it is now.
pub fn needs_a_look(error: &ClientError) -> bool {
    matches!(error, ClientError::Api { code, .. } if code == "hand_edits" || code == "code_changed")
}

/// The answer again, after the human saw the code as it is now.
pub fn with_seen(mut request: AnswerRequest, revision: Option<String>) -> AnswerRequest {
    request.words.seen = revision;
    request
}

/// Whether this answer can send the agents back to earlier code.
pub fn asks_corrections(answer: &Answer) -> bool {
    matches!(answer, Answer::RequestChanges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::EditedFile;

    fn edits(repo: &str) -> RepoEdits {
        RepoEdits {
            repo: repo.into(),
            files: vec![EditedFile {
                path: "b.rs".into(),
                from: Some("a.rs".into()),
                change: FileChange::Renamed,
                added: 1,
                removed: 0,
            }],
            ..RepoEdits::default()
        }
    }

    #[test]
    fn the_repository_is_named_when_there_are_several() {
        let one = edit_rows(&[edits("web")]);
        assert!(matches!(&one[..], [EditRow::File { path, .. }] if path == "b.rs"));
        let api = RepoEdits {
            repo: "api".into(),
            more_files: 7,
            rewritten: true,
            commits: vec![HandCommit {
                id: "4f2c91a".into(),
                title: "Fix".into(),
                author: "Ada".into(),
            }],
            ..RepoEdits::default()
        };
        let two = edit_rows(&[edits("web"), api]);
        assert_eq!(two[0], EditRow::Repo("web".into()));
        assert_eq!(two[2], EditRow::Repo("api".into()));
        assert!(matches!(
            two[3..],
            [EditRow::Note(_), EditRow::Note(_), EditRow::Commit(_)]
        ));
    }

    #[test]
    fn the_title_counts_everything_even_what_is_not_listed() {
        let mut many = edits("web");
        many.more_files = 4;
        assert_eq!(
            edits_title(&[many.clone()]),
            trn("ui.review.edits.files", 5)
        );
        many.more_commits = 2;
        let title = edits_title(&[many]);
        assert!(title.contains(&trn("ui.review.edits.commits", 2)));
        let only_branch = RepoEdits {
            rewritten: true,
            ..RepoEdits::default()
        };
        assert_eq!(edits_title(&[only_branch]), tr("ui.review.edits.branch"));
    }

    #[test]
    fn a_change_under_the_eyes_asks_for_another_look() {
        let at = |revision: Option<&str>| ReviewCode {
            revision: revision.map(str::to_owned),
            ..ReviewCode::default()
        };
        let mut look = LastLook::default();
        look.keep(&at(None));
        assert!(!look.is_old(&at(Some("a"))), "nothing was seen yet");
        look.keep(&at(Some("a")));
        look.keep(&at(Some("b")));
        assert!(look.is_old(&at(Some("b"))));
        // The review was answered meanwhile: nothing to compare with.
        assert!(!look.is_old(&at(None)));
        look.take(&at(Some("b")));
        assert!(!look.is_old(&at(Some("b"))));
        assert_eq!(look.revision().as_deref(), Some("b"));
    }

    #[test]
    fn only_a_refusal_about_the_code_asks_for_a_look() {
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: String::new(),
        };
        assert!(needs_a_look(&api("hand_edits")) && needs_a_look(&api("code_changed")));
        assert!(!needs_a_look(&api("unknown_request")));
        assert!(!needs_a_look(&ClientError::Loading));
    }

    #[test]
    fn corrections_say_when_the_edits_leave_the_code() {
        let mut code = ReviewCode {
            leaves_code: vec![edits("web")],
            ..ReviewCode::default()
        };
        // Made before the review opened again: only corrections change something for them.
        let aside = tr("ui.review.edits.put_aside");
        assert_eq!(what_happens(&code, true), std::slice::from_ref(&aside));
        assert_eq!(concerned(&code, true), [edits("web")]);
        assert!(what_happens(&code, false).is_empty());
        code.hand_edits = vec![edits("web")];
        assert_eq!(what_happens(&code, true), [aside]);
        let kept = tr("ui.review.edits.kept");
        assert_eq!(what_happens(&code, false), std::slice::from_ref(&kept));
        code.shared = true;
        code.leaves_code.clear();
        assert_eq!(
            what_happens(&code, true),
            [kept, tr("ui.review.edits.shared")]
        );
        assert!(what_happens(&ReviewCode::default(), true).is_empty());
    }
}
