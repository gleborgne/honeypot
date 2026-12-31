//! On a work to review: the report, and whether to read it before the code.

use honeypot_client::Decision;
use honeypot_client::board::BoardTask;

use super::report_name;
use crate::board::changed_nothing;
use crate::viewmodel::{TaskState, quick_review_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportOffer<'a> {
    /// The document to open.
    pub document: &'a str,
    /// It is the main button: nobody read it, and no reviewer asks for corrections.
    pub first: bool,
}

/// `decision`: what the task asks. `None` when the task has no review to do, no report, or when
/// its result is already what the request opens.
pub fn report_offer<'a>(
    task: &'a BoardTask,
    decision: Option<&Decision>,
) -> Option<ReportOffer<'a>> {
    if let Some(doc) = crate::board::synthesis::reading(task, decision) {
        return Some(ReportOffer {
            document: &doc.name,
            first: true,
        });
    }
    if changed_nothing(task) || TaskState::of_status(task.status, false) != TaskState::Review {
        return None;
    }
    let document = crate::board::synthesis::result(task, decision)
        .map(|d| d.name.as_str())
        .or_else(|| {
            report_name(task).filter(|name| {
                task.document_names
                    .iter()
                    .any(|d| d.name == *name && d.execution.is_none())
            })
        })?;
    let unread = (task.document_names.iter())
        .filter_map(|d| d.report.as_ref())
        .any(|report| report.unread);
    let reviews = decision.is_none_or(|decision| {
        quick_review_of(&decision.body).is_some_and(|review| !review.is_blocked())
    });
    Some(ReportOffer {
        document,
        first: unread && reviews,
    })
}

#[cfg(test)]
mod tests {
    use honeypot_client::board::{DocumentName, ReportBrief};
    use honeypot_client::{DecisionBody, VerdictKind, VerdictView};
    use honeypot_core::ExecutionStatus;

    use super::*;
    use crate::board::tests::sample::One;

    fn review(verdict: Option<VerdictKind>) -> DecisionBody {
        DecisionBody::DiffReview {
            summary: String::new(),
            files: 2,
            last_step: true,
            unchanged: false,
            verdict: verdict.map(|kind| VerdictView {
                kind,
                agent: "rev".into(),
                points: vec!["No test.".into()],
                criteria: vec![],
            }),
        }
    }

    /// `None` without an offer, else whether the report comes first.
    fn first(status: ExecutionStatus, asked: Option<DecisionBody>, unread: bool) -> Option<bool> {
        let mut one = One::running().idle(status);
        one.task.document_names = vec![DocumentName {
            version: 1,
            execution: None,
            conclusion: String::new(),
            name: "bilan".into(),
            title: "Bilan".into(),
            published_at: None,
            report: Some(ReportBrief {
                unread,
                ..ReportBrief::default()
            }),
        }];
        if let Some(body) = asked {
            one = one.asks(body);
        }
        report_offer(&one.task, one.inbox.first()).map(|offer| offer.first)
    }

    #[test]
    fn a_report_nobody_read_comes_before_the_review() {
        use ExecutionStatus::{Running, WaitingReview};
        assert_eq!(first(WaitingReview, Some(review(None)), true), Some(true));
        assert_eq!(first(WaitingReview, None, true), Some(true));
        assert_eq!(first(WaitingReview, Some(review(None)), false), Some(false));
        // What the reviewer refuses is seen first.
        let refused = review(Some(VerdictKind::ChangesRequested));
        assert_eq!(first(WaitingReview, Some(refused), true), Some(false));
        assert_eq!(first(Running, None, true), None);
    }
}
