//! The review beside the report of the work: while it runs, when it failed, and what it says.

use honeypot_client::board::BoardTask;
use honeypot_client::{FixSent, RemarkAction, RemarksDecided};
use honeypot_core::agent_review::{
    AgentReview, AgentReviewState, Remark, RemarkSeverity, ReviewScope,
};
use honeypot_core::{KanbanColumn, RequestId};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::remarks::{RemarkActions, RemarkRow, Ticks, actions, rows};
use super::standing::{failure, works};
use super::{current, is_fresh, reviewer};
use crate::board::span_words;
use crate::points::worded;
use crate::review::ReviewerWords;
use crate::roles::{fallback_words, short_name};

/// What a task shows of its review, under the head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewPane {
    Running(Running),
    /// The head says why: the report of the work stands alone.
    Failed,
    Opinion(Box<Opinion>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// "Review in progress".
    pub title: String,
    /// "for 3 min".
    pub since: Option<String>,
    /// What it reads, and that the human need not wait.
    pub text: String,
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opinion {
    pub title: String,
    /// "Reviewer, Claude Opus, 6 min".
    pub by: String,
    /// It read the work before the last correction.
    pub before: Option<String>,
    pub fallback: Option<String>,
    pub summary: Option<String>,
    pub remarks: Vec<RemarkRow>,
    /// `None`: nothing is left to decide.
    pub actions: Option<RemarkActions>,
}

impl Opinion {
    /// The three gestures can be pressed: the dark button is theirs, not "Review".
    pub fn leads(&self) -> bool {
        self.actions.as_ref().is_some_and(|actions| actions.ready)
    }
}

/// `files`: how many there are to read, when known. `None`: the task shows its usual home. An
/// agent works again, the review is over and decided, or there was none.
pub fn review_pane(
    task: &BoardTask,
    gate: Option<&RequestId>,
    files: Option<&honeypot_client::FilesToReview>,
    ticks: Option<&Ticks>,
    now: Timestamp,
) -> Option<ReviewPane> {
    let review = current(task)?;
    let of_now = gate.is_some() && is_fresh(review, gate);
    match review.state {
        AgentReviewState::Running => Some(ReviewPane::Running(running(review, files, now))),
        AgentReviewState::Failed { .. } => of_now.then_some(ReviewPane::Failed),
        AgentReviewState::Done => {
            let to_decide = review.open_remarks().next().is_some();
            // After an approval, what was left of the review is only history.
            let waits = gate.is_some() || task.column == KanbanColumn::ToReview;
            let shown = of_now || (to_decide && waits && !works(task));
            shown.then(|| {
                let ticks = Ticks::of(review, ticks);
                ReviewPane::Opinion(Box::new(opinion(task, review, gate, &ticks)))
            })
        }
        AgentReviewState::Stopped => None,
    }
}

pub fn running(
    review: &AgentReview,
    files: Option<&honeypot_client::FilesToReview>,
    now: Timestamp,
) -> Running {
    let count = files.and_then(|files| match review.scope {
        ReviewScope::All => Some(files.all),
        ReviewScope::LastBatch => files.last_batch,
    });
    let text = match (count.filter(|n| *n > 0), review.scope) {
        (Some(n), ReviewScope::All) => trn("ui.agent_review.running.files", n),
        (Some(n), ReviewScope::LastBatch) => trn("ui.agent_review.running.last_batch", n),
        (None, _) => tr("ui.agent_review.running.code"),
    };
    let since = span_words(review.started_at, now);
    Running {
        title: tr("ui.agent_review.head.running"),
        since: since.map(|time| trf("ui.agent_review.running.since", &[("time", time)])),
        text: format!("{text} {}", tr("ui.agent_review.running.no_wait")),
        fallback: review.fallback.as_ref().map(fallback_words),
    }
}

/// The tooltip of the button that stops it.
pub fn stop_label() -> String {
    tr("ui.agent_review.stop")
}

/// "The review failed: …". `None` when it did not.
pub fn failed(task: &BoardTask) -> Option<String> {
    current(task).and_then(failure)
}

pub fn opinion(
    task: &BoardTask,
    review: &AgentReview,
    gate: Option<&RequestId>,
    ticks: &Ticks,
) -> Opinion {
    let took = review
        .ended_at
        .and_then(|at| span_words(review.started_at, at));
    let by = [reviewer(), short_name(&review.agent)];
    let by: Vec<String> = by.into_iter().chain(took).collect();
    let said = worded(review.summary.as_deref()).map(str::to_owned);
    let nothing = || (review.remarks.is_empty()).then(|| tr("ui.agent_review.no_remark"));
    Opinion {
        title: tr("ui.agent_review.title"),
        by: by.join(", "),
        before: (!is_fresh(review, gate)).then(|| tr("ui.agent_review.before")),
        fallback: review.fallback.as_ref().map(fallback_words),
        summary: match (said, nothing()) {
            (Some(said), Some(nothing)) => Some(format!("{} {nothing}", said.trim())),
            (said, nothing) => said.or(nothing),
        },
        remarks: rows(task, review, ticks),
        actions: actions(review, ticks),
    }
}

/// The line of the reviewer in the guided review; it opens the same remarks. `None`: no review
/// has something to say there.
pub(crate) fn in_guided_review(task: &BoardTask) -> Option<ReviewerWords> {
    let review = current(task)?;
    let who = ("who", reviewer());
    let grave = |r: &&Remark| r.severity == RemarkSeverity::Grave;
    let (count, serious) = (
        review.remarks.len(),
        review.remarks.iter().filter(grave).count(),
    );
    let text = match (&review.state, count) {
        (AgentReviewState::Done, 0) => trf("ui.agent_review.line.clean", &[who]),
        (AgentReviewState::Done, _) => {
            let mut what = trn("ui.agent_review.line.remarks", count);
            if serious > 0 {
                let serious = trn("ui.agent_review.line.serious", serious);
                what = format!("{what}, {serious}");
            }
            trf("ui.agent_review.line", &[who, ("what", what)])
        }
        _ => return None,
    };
    Some(ReviewerWords {
        text,
        good: serious == 0,
        open: tr("ui.guided.reviewer.open"),
    })
}

/// Said once the decision is taken: "2 remarks sent to be fixed".
pub fn decided_words(decided: &RemarksDecided, count: usize, action: &RemarkAction) -> String {
    match (action, decided.sent) {
        (RemarkAction::Fix, Some(FixSent::Launch)) => trn("ui.agent_review.done.launched", count),
        (RemarkAction::Fix, _) => trn("ui.agent_review.done.sent", count),
        (RemarkAction::KeepAsPoints, _) => trn("ui.agent_review.done.kept", count),
        (RemarkAction::Dismiss { .. }, _) => trn("ui.agent_review.done.dismissed", count),
    }
}
