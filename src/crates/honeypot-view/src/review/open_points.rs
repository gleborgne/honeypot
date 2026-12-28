//! "Approve", and the three choices when points are still open: one choice for all of them, never
//! a plain yes.

use honeypot_client::{ReviewDecision, ReviewWords};
use honeypot_core::OpenChoice;
use honeypot_core::projection::PointState;
use honeypot_core::review_guide::RequestState;
use honeypot_i18n::{tr, trf, trn};

use super::request::worker;
use super::{Panel, Review};
use crate::points::worded;
use crate::style::AppIcon;

/// What "Approve" does.
#[derive(Debug, Clone, PartialEq)]
pub enum Approval {
    /// Points are still open: show the three choices ([`super::Panel::OpenPoints`]).
    Ask(OpenPointsPanel),
    /// Give it to `approve_review`, or to `approve_task`.
    Send(Box<ReviewDecision>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPointsPanel {
    /// "Point 16 is to resume", "Points 15 and 16 are open".
    pub title: String,
    /// "Approving also accepts the 2 requests you did not look at."
    pub note: Option<String>,
    pub ids: Vec<u64>,
    pub choices: Vec<OpenLine>,
    /// "Back to the review", "Close" on the phone.
    pub back: String,
}

/// Once pressed: [`Review::decision`] with this choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenLine {
    pub choice: OpenChoice,
    pub icon: AppIcon,
    /// "Send it back to Dev".
    pub label: String,
    /// "The task goes on, with this point only".
    pub detail: String,
}

/// "Approve" was pressed.
pub fn approve(review: &Review<'_>) -> Approval {
    match open_points_panel(review) {
        Some(panel) => Approval::Ask(panel),
        None => Approval::Send(Box::new(review.decision(None))),
    }
}

/// `None`: no point is open.
pub fn open_points_panel(review: &Review<'_>) -> Option<OpenPointsPanel> {
    let ids = review.open_points();
    if ids.is_empty() {
        return None;
    }
    let count = ids.len();
    let to_check = review.tally().to_check;
    let closes = review.writing.panel.is_some_and(Panel::closes);
    let approving = |detail: String| match closes {
        true => trf("ui.guided.open.and_closes", &[("detail", detail)]),
        false => detail,
    };
    let send_back = || OpenLine {
        choice: OpenChoice::SendBack,
        icon: AppIcon::Rollback,
        label: match agent(review, &ids) {
            Some(who) => trf(
                "ui.guided.open.send_back",
                &[("n", count.to_string()), ("who", who)],
            ),
            None => trn("ui.guided.open.send_back.any", count),
        },
        detail: trn("ui.guided.open.send_back.detail", count),
    };
    let mut choices = Vec::new();
    // Where corrections would stop the work, nothing can be sent back.
    choices.extend((!review.writing.stops()).then(send_back));
    choices.push(OpenLine {
        choice: OpenChoice::NewTask,
        icon: AppIcon::External,
        label: tr("ui.guided.open.new_task"),
        detail: approving(trn("ui.guided.open.new_task.detail", count)),
    });
    choices.push(OpenLine {
        choice: OpenChoice::MarkDone,
        icon: AppIcon::Verified,
        label: tr("ui.guided.open.mark_done"),
        detail: approving(tr("ui.guided.open.mark_done.detail")),
    });
    choices.push(OpenLine {
        choice: OpenChoice::Accept,
        icon: AppIcon::Check,
        label: tr("ui.review.approve_anyway"),
        detail: approving(trn("ui.guided.open.accept.detail", count)),
    });
    Some(OpenPointsPanel {
        title: open_title(review, &ids),
        note: (to_check > 0).then(|| trn("ui.guided.open.accepts", to_check)),
        ids,
        choices,
        back: tr(match review.narrow {
            true => "ui.guided.close",
            false => "ui.guided.open.back",
        }),
    })
}

/// "Point 16 is to resume"; "Points 15 and 16 are open".
pub(super) fn open_title(review: &Review<'_>, ids: &[u64]) -> String {
    let state = |id: u64| review.request(id).map(|request| review.state(request));
    let resume = |id: u64| (review.point(id)).is_some_and(|p| p.state == PointState::ToResume);
    if !ids.is_empty()
        && ids.iter().all(|id| {
            review.request(*id).is_none()
                && review
                    .point(*id)
                    .is_some_and(|p| p.state == PointState::Available)
        })
    {
        return trf(
            "ui.guided.open.unsent",
            &[
                ("n", ids.len().to_string()),
                ("numbers", review.listed(ids)),
            ],
        );
    }
    let key = match ids {
        [one] => match state(*one) {
            Some(RequestState::Redo) => "ui.guided.open.redo",
            Some(RequestState::ToResume) => "ui.guided.open.to_resume",
            None if resume(*one) => "ui.guided.open.to_resume",
            _ => "ui.guided.open.title",
        },
        _ => "ui.guided.open.title",
    };
    let args = [
        ("n", ids.len().to_string()),
        ("numbers", review.listed(ids)),
    ];
    trf(key, &args)
}

/// Who gets them again: the agent of these points, else the only one that answered this review.
/// `None` when there are several.
pub(super) fn agent(review: &Review<'_>, ids: &[u64]) -> Option<String> {
    let only = |ids: &mut dyn Iterator<Item = u64>| {
        let mut names = ids.filter_map(|id| worker(review, id));
        let first = names.next()?;
        Some(names.all(|name| name == first).then_some(first))
    };
    let requests = || only(&mut review.guide.requests.iter().map(|r| r.point));
    only(&mut ids.iter().copied()).or_else(requests).flatten()
}

/// Whether what is written stays in the draft once this answer is in: it did not leave with it.
pub fn keeps_draft(open: Option<OpenChoice>) -> bool {
    open == Some(OpenChoice::SendBack)
}

impl Review<'_> {
    /// The answer to the review as it is on the screen: the message, the comments, the version of
    /// the code and of the documents. For the corrections too: give `None`.
    ///
    /// A save of the draft on its way comes first ([`super::Writing::saved`]): it changes the
    /// revision this answer names, and the service would refuse it.
    ///
    /// Sending the open points back sends them alone: the panel says so, and does not show the
    /// message nor the comments. They stay in the draft, which this answer does not name.
    pub fn decision(&self, open: Option<OpenChoice>) -> ReviewDecision {
        let writing = self.writing;
        let mut words = ReviewWords::seen(self.seen());
        let with_draft = !keeps_draft(open);
        if with_draft {
            words.message = worded(Some(&writing.message)).map(str::to_owned);
            words.comments = writing.comments.notes();
        }
        ReviewDecision {
            words,
            documents: self.documents.clone(),
            draft: with_draft.then(|| writing.revision()),
            open,
        }
    }
}
