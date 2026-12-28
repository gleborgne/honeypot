//! May the human approve a review without opening it? One rule for every place outside the
//! Review screen: Board card, task list and its preview, card of the thread.

use honeypot_client::{DecisionBody, VerdictKind, VerdictView};
use honeypot_i18n::{tr, trf};

use super::Choice;

/// What a pending review offers outside the Review screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickReview {
    /// The reviewer agent approved: open the review, or approve right away.
    Ready,
    /// It asks for changes: what blocks first, and one button that opens the review.
    Blocked { sentence: String },
    /// No agent reviewed this work: say so, and leave the human the same choice.
    NoVerdict,
    /// No file changed: there is a result to read, not code to review.
    Unchanged,
}

/// The rule.
pub fn quick_review(verdict: Option<&VerdictView>) -> QuickReview {
    match verdict {
        None => QuickReview::NoVerdict,
        Some(v) if v.kind == VerdictKind::Approved => QuickReview::Ready,
        Some(v) => {
            let point = v.points.iter().map(|p| p.trim()).find(|p| !p.is_empty());
            QuickReview::Blocked {
                sentence: match point {
                    Some(point) => point.to_owned(),
                    None => trf(
                        "ui.review.verdict.changes_requested",
                        &[("agent", v.agent.clone())],
                    ),
                },
            }
        }
    }
}

/// The same for a request of the inbox; `None` when it is not a review of the code.
pub fn quick_review_of(body: &DecisionBody) -> Option<QuickReview> {
    match body {
        DecisionBody::DiffReview {
            verdict, unchanged, ..
        } => Some(match quick_review(verdict.as_ref()) {
            blocked @ QuickReview::Blocked { .. } => blocked,
            _ if *unchanged => QuickReview::Unchanged,
            rule => rule,
        }),
        _ => None,
    }
}

impl QuickReview {
    pub fn is_blocked(&self) -> bool {
        matches!(self, Self::Blocked { .. })
    }

    /// The buttons, main one first.
    pub fn choices(&self) -> Vec<Choice> {
        match self {
            Self::Ready | Self::NoVerdict => vec![Choice::OpenReview, Choice::ApproveReview],
            Self::Blocked { .. } => vec![Choice::OpenReview],
            Self::Unchanged => vec![Choice::ReadResult, Choice::ApproveReview],
        }
    }

    /// What to say before the summary; nothing when the reviewer approved.
    pub fn notice(&self) -> Option<String> {
        match self {
            Self::Ready | Self::Unchanged => None,
            Self::Blocked { sentence } => Some(trf(
                "ui.review.quick.blocker",
                &[("point", sentence.clone())],
            )),
            Self::NoVerdict => Some(tr("ui.review.quick.no_verdict")),
        }
    }

    /// The label of the button that opens the review.
    pub fn open_label(&self) -> String {
        tr(match self {
            Self::Blocked { .. } => "ui.review.quick.see_blocker",
            Self::Unchanged => "ui.lifecycle.action.see_result",
            Self::Ready | Self::NoVerdict => "ui.board.act.review",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(kind: VerdictKind, points: &[&str]) -> VerdictView {
        VerdictView {
            kind,
            agent: "rev".into(),
            points: points.iter().map(|p| (*p).to_owned()).collect(),
            criteria: vec![],
        }
    }

    #[test]
    fn an_approved_work_can_be_approved_without_opening_it() {
        let rule = quick_review(Some(&verdict(VerdictKind::Approved, &[])));
        assert_eq!(rule, QuickReview::Ready);
        assert_eq!(rule.choices(), [Choice::OpenReview, Choice::ApproveReview]);
        assert_eq!(rule.notice(), None);
    }

    #[test]
    fn a_blocker_is_shown_and_only_opens_the_review() {
        let points = [" ", "The choice is lost.", "No test."];
        let rule = quick_review(Some(&verdict(VerdictKind::ChangesRequested, &points)));
        assert!(rule.is_blocked());
        assert_eq!(rule.choices(), [Choice::OpenReview]);
        assert!(rule.notice().unwrap().contains("The choice is lost."));
        assert_eq!(rule.open_label(), tr("ui.review.quick.see_blocker"));
        // A reviewer that says no without a reason still blocks.
        let silent = quick_review(Some(&verdict(VerdictKind::ChangesRequested, &[])));
        assert_eq!(silent.choices(), [Choice::OpenReview]);
        assert!(silent.notice().unwrap().contains("rev"));
    }

    #[test]
    fn without_changed_code_there_is_a_result_to_read_and_no_review() {
        let body = |verdict: Option<VerdictView>| DecisionBody::DiffReview {
            summary: String::new(),
            files: 0,
            last_step: true,
            unchanged: true,
            verdict,
        };
        let rule = quick_review_of(&body(None)).unwrap();
        assert_eq!(rule.choices(), [Choice::ReadResult, Choice::ApproveReview]);
        assert_eq!(rule.notice(), None);
        // What a reviewer refuses stays refused.
        let blocked = body(Some(verdict(VerdictKind::ChangesRequested, &["No"])));
        assert!(quick_review_of(&blocked).unwrap().is_blocked());
    }

    #[test]
    fn without_a_verdict_the_work_can_be_approved_and_it_is_said() {
        let rule = quick_review(None);
        assert_eq!(rule.choices(), [Choice::OpenReview, Choice::ApproveReview]);
        assert_eq!(rule.notice(), Some(tr("ui.review.quick.no_verdict")));
        assert_eq!(rule.open_label(), tr("ui.board.act.review"));
    }
}
