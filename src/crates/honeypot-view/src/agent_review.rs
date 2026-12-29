//! A review by an agent (spec §8 "A review by an agent"), in words: how to ask for one, what it
//! does, its remarks and what became of each. Pure functions: the PC and the phone draw what they
//! say and add no word.
//!
//! In French, "revue" is the work of an agent and "relecture" the one of the human. The agent is
//! always called by its role: [`reviewer`].

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, ReviewOffer};
use honeypot_core::agent_review::{AgentReview, AgentReviewState};
use honeypot_core::{ExecutionId, ExecutionStatus, RequestId};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::board::span_words;
use crate::roles::{model_name, short_name};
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
pub use at_launch::{AtLaunch, at_launch, launch_answer};
pub use opinion::{
    FailedCriterion, Opinion, ReviewPane, Running, decided_words, failed, opinion, review_pane,
    running, stop_label,
};
pub(crate) use opinion::{in_guided_review, stands_against};
pub use phone::{ReviewEntry, TickWords, review_entry, review_time, running_bar, tick_words};
pub use remarks::{
    BecameOf, DismissRemarks, RemarkActions, RemarkLink, RemarkRow, RemarkTarget, Ticks,
    dismiss_form, place_lost, replaced,
};
pub use standing::{Standing, notice, phrase, standing};
pub(crate) use standing::{failed_after, head, is_reviewing, told};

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

/// The reading by the human that goes with the review of the agent: the gate of the run it read.
/// When that run no longer waits, or nothing was read yet, the one of the run the service would
/// read.
pub fn gate_reviewed<'a>(
    task: &BoardTask,
    inbox: &'a [Decision],
    offer: Option<&ReviewOffer>,
) -> Option<&'a RequestId> {
    let review = task.agent_review.as_deref();
    let of_run = |run: &ExecutionId| {
        let gates = || inbox.iter().filter(|d| &d.execution == run);
        let same = |d: &&Decision| review.and_then(|r| r.request.as_ref()) == Some(&d.id);
        gate(task, gates().filter(same)).or_else(|| gate(task, gates()))
    };
    (review.and_then(|review| of_run(&review.reviewed)))
        .or_else(|| of_run(offer?.reviewed.as_ref()?))
        .or_else(|| gate(task, inbox.iter()))
}

/// The review read the work that waits now, not the one before a correction.
pub(crate) fn is_fresh(review: &AgentReview, gate: Option<&RequestId>) -> bool {
    match (&review.request, gate) {
        (Some(of), Some(gate)) => of == gate,
        (None, None) => true,
        _ => false,
    }
}

/// The review read the work the human has before them now: the one their gate waits on or, for a
/// run that ended well without a gate, the last run of the task. Nothing else shows the review of
/// that one: its summary, or why it failed.
pub(crate) fn is_of_now(task: &BoardTask, review: &AgentReview, gate: Option<&RequestId>) -> bool {
    let last = || {
        let run = task.latest_execution.as_ref();
        run.is_none_or(|run| *run == review.reviewed)
    };
    let ended = task.status == Some(ExecutionStatus::Succeeded);
    is_fresh(review, gate) && (gate.is_some() || ended && last() && !standing::works(task))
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

/// "About 90,000 to 200,000 tokens for these 2 agents.", or "Cost: unknown" as soon as one is.
pub(crate) fn shared_cost_words(
    costs: Option<&[honeypot_core::agent_review::ReviewCost]>,
) -> String {
    let Some(costs) = costs else {
        return cost_words(None);
    };
    let sum = |of: fn(&honeypot_core::agent_review::ReviewCost) -> u64| {
        thousands(costs.iter().map(of).sum())
    };
    trf(
        "ui.agent_review.cost.shared",
        &[
            ("n", costs.len().to_string()),
            ("low", sum(|cost| cost.low)),
            ("high", sum(|cost| cost.high)),
        ],
    )
}

/// The reviewer behind a run: "Claude Opus", with its effort when another one differs by it only.
pub(crate) fn reader_name(review: &AgentReview, run: &ExecutionId) -> Option<String> {
    let reader = review.reader(run)?;
    let name = short_name(&reader.agent);
    let alike = review
        .readers
        .iter()
        .filter(|r| short_name(&r.agent) == name);
    Some(match alike.count() {
        0 | 1 => name,
        _ => model_name(&reader.agent),
    })
}

/// Every reviewer: "Claude Opus, Codex GPT-6".
pub(crate) fn reader_names(review: &AgentReview) -> String {
    if review.readers.is_empty() {
        return short_name(&review.agent);
    }
    let names = review.readers.iter();
    let names = names.filter_map(|r| reader_name(review, &r.execution));
    names.collect::<Vec<_>>().join(" + ")
}
