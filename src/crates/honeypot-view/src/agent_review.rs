//! A review by an agent (spec §8 "A review by an agent"), in words: how to ask for one, what it
//! does, its remarks and what became of each. Pure functions: the PC and the phone draw what they
//! say and add no word.
//!
//! In French, "revue" is the work of an agent and "relecture" the one of the human. The agent is
//! always called by its role: [`reviewer`].

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::RequestId;
use honeypot_core::agent_review::{AgentReview, AgentReviewState};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::board::span_words;
use crate::thread::session::thousands;

mod asking;
mod at_launch;
mod opinion;
mod phone;
mod remarks;
mod standing;
#[cfg(test)]
mod tests;

pub use asking::{Ask, AskButton, AskForm, ModelChoice, ScopeChoice, ask, ask_button};
pub use at_launch::{AtLaunch, at_launch};
pub(crate) use opinion::in_guided_review;
pub use opinion::{
    Opinion, ReviewPane, Running, decided_words, failed, opinion, review_pane, running, stop_label,
};
pub use phone::{ReviewEntry, TickWords, review_entry, review_time, running_bar, tick_words};
pub use remarks::{
    BecameOf, DismissRemarks, RemarkActions, RemarkLink, RemarkRow, RemarkTarget, Ticks,
    dismiss_form, place_gone,
};
pub use standing::{Standing, notice, phrase, standing};
pub(crate) use standing::{head, is_reviewing, told};

/// "Reviewer": the name of the agent that reviews, everywhere.
pub fn reviewer() -> String {
    tr("ui.agent_review.who")
}

/// The review of the task that is still worth a word: not one of a closed task, nor one the
/// human stopped.
pub(crate) fn current(task: &BoardTask) -> Option<&AgentReview> {
    let review = task.agent_review.as_deref()?;
    let gone = task.closed_at.is_some() || review.state == AgentReviewState::Stopped;
    (!gone).then_some(review)
}

/// The reading of the work by the human that waits on this task.
pub fn gate<'a>(
    task: &BoardTask,
    mut inbox: impl Iterator<Item = &'a Decision>,
) -> Option<&'a RequestId> {
    let waits = |d: &&Decision| {
        d.task == task.id && matches!(d.body, DecisionBody::DiffReview { .. }) && !d.agent_at_work
    };
    inbox.find(waits).map(|decision| &decision.id)
}

/// The review read the work that waits now, not the one before a correction.
pub(crate) fn is_fresh(review: &AgentReview, gate: Option<&RequestId>) -> bool {
    match (&review.request, gate) {
        (Some(of), Some(gate)) => of == gate,
        (None, None) => true,
        _ => false,
    }
}

/// How long it reads, or read: "6 min". Empty in the first minute.
pub(crate) fn span(review: &AgentReview, now: Timestamp) -> String {
    let end = review.ended_at.unwrap_or(now);
    span_words(review.started_at, end).unwrap_or_default()
}

/// "Your last 6 reviews: 40,000 to 90,000 tokens.", or "Cost: unknown".
pub(crate) fn cost_words(cost: Option<&honeypot_core::agent_review::ReviewCost>) -> String {
    match cost {
        None => tr("ui.agent_review.cost.unknown"),
        Some(cost) => trf(
            "ui.agent_review.cost",
            &[
                ("n", cost.samples.to_string()),
                ("low", thousands(cost.low)),
                ("high", thousands(cost.high)),
            ],
        ),
    }
}
