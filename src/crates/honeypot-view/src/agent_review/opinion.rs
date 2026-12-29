//! The review beside the report of the work: while it runs, when it failed, and what it says.

use honeypot_client::board::BoardTask;
use honeypot_client::{FixSent, RemarkAction, RemarksDecided};
use honeypot_core::agent_review::{
    AgentReview, AgentReviewState, Remark, RemarkSeverity, ReviewOpinion, ReviewReader, ReviewScope,
};
use honeypot_core::{ExecutionId, KanbanColumn, RequestId};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::remarks::{RemarkActions, RemarkRow, Ticks, actions, criterion_text, rows};
use super::standing::{failure, failure_of, works};
use super::{current, is_fresh, is_of_now, reader_name, reader_names, reviewer};
use crate::board::span_words;
use crate::points::worded;
use crate::review::ReviewerWords;
use crate::roles::fallback_words;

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
    /// Where each reviewer is, when there are several: "Claude Opus: has finished".
    pub readers: Vec<String>,
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opinion {
    /// Its run, given back with what the human does of it.
    pub review: ExecutionId,
    pub title: String,
    /// "Reviewer, Claude Opus, 6 min".
    pub by: String,
    /// It read the work before the last correction.
    pub before: Option<String>,
    pub fallback: Option<String>,
    pub summary: Option<String>,
    /// The success criteria it found not met.
    pub failed: Vec<FailedCriterion>,
    pub remarks: Vec<RemarkRow>,
    /// `None`: nothing is left to decide.
    pub actions: Option<RemarkActions>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCriterion {
    /// "Criterion 2: The search works by name".
    pub text: String,
    /// "Not met, according to Reviewer".
    pub said: String,
    /// Why, in its words.
    pub note: Option<String>,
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
    let of_now = is_of_now(task, review, gate);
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
        readers: match review.is_shared() {
            true => readers_words(review),
            false => Vec::new(),
        },
        fallback: review.fallback.as_ref().map(fallback_words),
    }
}

/// What each of several reviewers does, or said of the whole.
fn readers_words(review: &AgentReview) -> Vec<String> {
    let line = |reader: &ReviewReader| {
        let who = reader_name(review, &reader.execution).unwrap_or_default();
        let said = worded(reader.summary.as_deref()).map(|said| said.trim().to_owned());
        let what = match &reader.state {
            AgentReviewState::Running => tr("ui.agent_review.reader.reads"),
            AgentReviewState::Stopped => tr("ui.agent_review.reader.stopped"),
            AgentReviewState::Failed { .. } => failure_of(&reader.state).unwrap_or_default(),
            AgentReviewState::Done if review.is_running() => tr("ui.agent_review.reader.over"),
            AgentReviewState::Done => said.unwrap_or_else(|| {
                tr(match reader.opinion {
                    Some(ReviewOpinion::ChangesRequested) => "ui.agent_review.reader.changes",
                    _ => "ui.agent_review.reader.approves",
                })
            }),
        };
        trf("ui.agent_review.reader", &[("who", who), ("what", what)])
    };
    review.readers.iter().map(line).collect()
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
    let by = [reviewer(), reader_names(review)];
    let by: Vec<String> = by.into_iter().chain(took).collect();
    let said = match review.is_shared() {
        true => Some(readers_words(review).join("\n\n")),
        false => worded(review.summary.as_deref()).map(str::to_owned),
    };
    let nothing = || {
        let key = match asks_changes(review) {
            true => trf("ui.guided.reviewer.changes", &[("who", reviewer())]),
            false => tr("ui.agent_review.no_remark"),
        };
        review.remarks.is_empty().then_some(key)
    };
    Opinion {
        review: review.execution.clone(),
        title: tr("ui.agent_review.title"),
        by: by.join(", "),
        before: (!is_fresh(review, gate)).then(|| tr("ui.agent_review.before")),
        fallback: review.fallback.as_ref().map(fallback_words),
        summary: match (said, nothing()) {
            (Some(said), Some(nothing)) if !review.is_shared() => {
                Some(format!("{} {nothing}", said.trim()))
            }
            (said, nothing) => said.or(nothing),
        },
        failed: failed_criteria(task, review),
        remarks: rows(task, review, ticks),
        actions: actions(review, ticks),
    }
}

fn failed_criteria(task: &BoardTask, review: &AgentReview) -> Vec<FailedCriterion> {
    let failed = review.criteria.iter().filter(|c| !c.passed);
    let failed = failed.map(|criterion| FailedCriterion {
        text: criterion_text(task, criterion.id),
        said: trf("ui.guided.criterion.not_met", &[("who", reviewer())]),
        note: worded(criterion.note.as_deref()).map(str::to_owned),
    });
    failed.collect()
}

/// The reviewer said no, with remarks or without any: its opinion decides, not their weight.
pub(super) fn asks_changes(review: &AgentReview) -> bool {
    let refused = review.opinion == Some(ReviewOpinion::ChangesRequested);
    refused || review.criteria.iter().any(|criterion| !criterion.passed)
}

/// What the reviewer holds against an approval of the work that waits on `request`, in one
/// sentence. `None`: it said yes, it read another work, or the human decided each of its remarks.
pub(crate) fn stands_against(task: &BoardTask, request: Option<&RequestId>) -> Option<String> {
    let review = current(task).filter(|review| is_fresh(review, request))?;
    if review.state != AgentReviewState::Done || !asks_changes(review) {
        return None;
    }
    if let Some(remark) = review.open_remarks().min_by_key(|r| match r.severity {
        RemarkSeverity::Grave => 0,
        RemarkSeverity::Medium => 1,
        RemarkSeverity::Light => 2,
    }) {
        return Some(remark.title.trim().to_owned());
    }
    if !review.remarks.is_empty() {
        return None;
    }
    let criterion = review.criteria.iter().find(|criterion| !criterion.passed);
    Some(match criterion {
        Some(criterion) => criterion_text(task, criterion.id),
        None => trf(
            "ui.review.verdict.changes_requested",
            &[("agent", reviewer())],
        ),
    })
}

/// The line of the reviewer in the guided review of `request`; it opens the same remarks. `None`:
/// no review of this very work has something to say. An older one is not its opinion.
pub(crate) fn in_guided_review(
    task: &BoardTask,
    request: Option<&RequestId>,
) -> Option<ReviewerWords> {
    let review = current(task).filter(|review| is_fresh(review, request))?;
    reviewer_words(review)
}

/// `None`: its review did not end.
pub(super) fn reviewer_words(review: &AgentReview) -> Option<ReviewerWords> {
    let who = ("who", reviewer());
    let grave = |r: &&Remark| r.severity == RemarkSeverity::Grave;
    let (count, serious) = (
        review.remarks.len(),
        review.remarks.iter().filter(grave).count(),
    );
    let text = match (&review.state, count) {
        (AgentReviewState::Done, 0) if asks_changes(review) => {
            trf("ui.guided.reviewer.changes", &[who])
        }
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
        good: serious == 0 && !asks_changes(review),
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
