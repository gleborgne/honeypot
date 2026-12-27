//! The code behind the demo review: changed by hand, reviewed before, or changing under the eyes.

use std::time::{Duration, Instant};

use honeypot_core::{
    EditedFile, ExecutionId, FileChange, HandCommit, NoteLines, NoteSide, RepoEdits, RequestId,
    ReviewNote, TaskId,
};
use jiff::{Timestamp, ToSpan};

use super::sample::{sample_diff, tokens_since};
use super::{MockClient, exec_id};
use crate::{
    Answer, AnswerRequest, ClientError, ClientResult, DiffData, LastReview, RepoSince, ReviewBase,
    ReviewClient, ReviewCode, ReviewView, ServiceClient,
};

/// The task whose review the demo shows.
const TASK: &str = "t-theme";
const REQUEST: &str = "req-diff";
const REPO: &str = "back-office";
/// How long the code stays as it is before somebody changes it.
const QUIET: Duration = Duration::from_secs(3);

/// What happened to the code of the demo review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockReview {
    /// Changed by hand before it is opened.
    HandEdits,
    /// The same, in the folder of the person.
    SharedEdits,
    /// Changed by hand a moment after it is opened.
    Moving,
    /// The agents answered a first review.
    Again,
    /// The same, and the branch was rebased meanwhile.
    AgainGone,
    /// An agent still works on it.
    Held,
    /// Its changes cannot be read.
    Unreadable,
}

impl MockReview {
    pub fn of_screen(name: &str) -> Option<Self> {
        Some(match name {
            "review-hand-edits" | "dialog-hand-edits" | "dialog-approve-close-edits" => {
                Self::HandEdits
            }
            "review-shared-edits" => Self::SharedEdits,
            "review-moving" | "dialog-approve-close-moving" => Self::Moving,
            "review-again" => Self::Again,
            "review-again-gone" => Self::AgainGone,
            "review-held" => Self::Held,
            "review-unreadable" => Self::Unreadable,
            _ => return None,
        })
    }
}

pub(super) struct Demo {
    case: MockReview,
    opened: Option<Instant>,
}

impl MockClient {
    /// A demo whose review has a story.
    pub fn with_review(self, case: MockReview) -> Self {
        let mut state = self.lock();
        state.review = Some(Demo { case, opened: None });
        if case == MockReview::Held {
            let reviews = state.decisions.iter_mut();
            reviews
                .filter(|decision| decision.id.as_str() == REQUEST)
                .for_each(|decision| decision.agent_at_work = true);
        }
        drop(state);
        self
    }

    /// The changes of the demo review; `None` for any other run.
    pub(super) fn review_diff(&self, execution: &ExecutionId) -> Option<ClientResult<DiffData>> {
        if execution != &exec_id(TASK) {
            return None;
        }
        let state = self.lock();
        let unreadable = (state.review.as_ref()).is_some_and(|d| d.case == MockReview::Unreadable);
        Some(if unreadable {
            Err(ClientError::Api {
                code: "git".into(),
                message: "the worktree cannot be read".into(),
            })
        } else {
            Ok(super::sample::theme_diff())
        })
    }
}

impl Demo {
    pub(super) fn code(&mut self) -> ReviewCode {
        let opened = *self.opened.get_or_insert_with(Instant::now);
        let edited = match self.case {
            MockReview::HandEdits | MockReview::SharedEdits => true,
            MockReview::Moving => opened.elapsed() > QUIET,
            MockReview::Again
            | MockReview::AgainGone
            | MockReview::Held
            | MockReview::Unreadable => false,
        };
        let hand_edits = if edited { vec![edits()] } else { Vec::new() };
        let puts_aside = self.case == MockReview::HandEdits;
        ReviewCode {
            request: Some(RequestId::from(REQUEST)),
            revision: Some(if edited { "edited" } else { "opened" }.to_owned()),
            shared: self.case == MockReview::SharedEdits,
            puts_aside,
            leaves_code: if puts_aside {
                hand_edits.clone()
            } else {
                Vec::new()
            },
            hand_edits,
            last_review: match self.case {
                MockReview::Again => Some(last_review(ReviewBase::LastReview)),
                MockReview::AgainGone => Some(last_review(ReviewBase::Rewritten)),
                _ => None,
            },
        }
    }

    /// What the service would refuse.
    pub(super) fn check(&mut self, answer: &AnswerRequest) -> ClientResult<()> {
        let code = self.code();
        let refused = match &answer.words.seen {
            _ if answer.answer == Answer::Abort => return Ok(()),
            None if !code.hand_edits.is_empty() => "hand_edits",
            Some(seen) if Some(seen) != code.revision.as_ref() => "code_changed",
            _ => return Ok(()),
        };
        Err(ClientError::Api {
            code: refused.into(),
            message: String::new(),
        })
    }
}

impl ReviewClient for MockClient {
    fn review_code(&self, execution: &ExecutionId) -> ClientResult<ReviewCode> {
        let mut state = self.lock();
        if let Some(code) = state.plan_code(execution) {
            return Ok(code);
        }
        let demo = state.review.as_mut();
        let demo = demo.filter(|_| execution == &exec_id(TASK));
        Ok(demo.map(Demo::code).unwrap_or_default())
    }

    fn review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        self.review(task)
    }
}

impl super::State {
    /// Refuses an answer to the review whose code is not the one the human saw.
    pub(super) fn check_review(
        &mut self,
        request: &RequestId,
        answer: &AnswerRequest,
    ) -> ClientResult<()> {
        let decision = self.decisions.iter().find(|d| &d.id == request);
        if decision.is_none_or(|d| d.task.as_str() != TASK) {
            return Ok(());
        }
        match &mut self.review {
            Some(demo) => demo.check(answer),
            None => Ok(()),
        }
    }
}

fn edits() -> RepoEdits {
    let file = |path: &str, change, added, removed| EditedFile {
        path: path.into(),
        from: None,
        change,
        added,
        removed,
    };
    RepoEdits {
        repo: REPO.into(),
        files: vec![
            file("src/theme/tokens.css", FileChange::Modified, 3, 1),
            EditedFile {
                from: Some("src/theme/dark-old.css".into()),
                ..file("src/theme/dark.css", FileChange::Renamed, 0, 0)
            },
            file("src/theme/focus-ring.css", FileChange::Added, 12, 0),
            file(
                "src/components/legacy/navigation/SidebarWithLegacyThemeSwitcher.tsx",
                FileChange::Deleted,
                0,
                148,
            ),
        ],
        commits: vec![HandCommit {
            id: "4f2c91a".into(),
            title: "Focus visible sur fond sombre".into(),
            author: "Camille".into(),
        }],
        ..RepoEdits::default()
    }
}

fn last_review(base: ReviewBase) -> LastReview {
    let since = DiffData {
        files: vec![
            tokens_since(),
            sample_diff("src/settings/Theme.tsx", 6, 2),
            sample_diff("tests/theme.spec.ts", 9, 0),
        ],
    };
    LastReview {
        at: Timestamp::now() - 2.hours(),
        message: Some("Bon début. Les contrastes d'abord, le reste ensuite.".into()),
        comments: comments(),
        repos: vec![RepoSince {
            repo: REPO.into(),
            base,
        }],
        diff: if base == ReviewBase::LastReview {
            since
        } else {
            super::sample::theme_diff()
        },
    }
}

fn comments() -> Vec<ReviewNote> {
    let lines = |start, end| {
        Some(NoteLines {
            side: NoteSide::New,
            start,
            end,
        })
    };
    vec![
        ReviewNote {
            path: "src/theme/tokens.css".into(),
            lines: lines(15, 16),
            code: "  --surface-0: #15161a;\n  --ink-0: #b9b9c0;".into(),
            text: "Le texte est trop pâle sur ce fond. Il faut 4,5 pour 1.".into(),
        },
        ReviewNote {
            path: "src/layout/Topbar.tsx".into(),
            lines: lines(14, 14),
            code: "    let value_1 = ticket.field(\"System.Field1\")?;".into(),
            text: "Prends le même nom que dans la barre de gauche.".into(),
        },
        ReviewNote {
            path: "src/settings/Theme.tsx".into(),
            lines: None,
            code: String::new(),
            text: "Garde le choix de la personne quand elle revient.".into(),
        },
        ReviewNote {
            path: "src/theme/old-colors.css".into(),
            lines: lines(3, 9),
            code: ".sidebar {\n  color: #222;\n}".into(),
            text: "Ce fichier sert encore ?".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReviewWords, ServiceClient};

    #[test]
    fn hand_edits_hold_the_answer_until_they_are_seen() {
        let client = MockClient::new().with_review(MockReview::HandEdits);
        let inbox = client.inbox().unwrap();
        let review = inbox.iter().find(|d| d.task.as_str() == TASK).unwrap();
        let answer = |seen: Option<&str>| {
            let words = ReviewWords::seen(seen.map(str::to_owned));
            let request = AnswerRequest {
                words,
                ..Answer::Approve.into()
            };
            client.answer(&review.id, request)
        };
        let refused = |result| match result {
            Err(ClientError::Api { code, .. }) => code,
            other => panic!("{other:?}"),
        };
        assert_eq!(refused(answer(None)), "hand_edits");
        assert_eq!(refused(answer(Some("opened"))), "code_changed");
        let code = client.review_code(&review.execution).unwrap();
        answer(code.revision.as_deref()).unwrap();
    }
}
