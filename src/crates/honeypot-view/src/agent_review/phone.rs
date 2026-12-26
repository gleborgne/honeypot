//! The review by an agent on the phone: its line on the page of the task, and the words of the
//! buttons for each number of ticked remarks, since the page counts the ticks and writes nothing.

use honeypot_client::ReviewOffer;
use honeypot_client::board::BoardTask;
use honeypot_core::RequestId;
use honeypot_core::agent_review::AgentReview;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::opinion::reviewer_words;
use super::standing::{head, worker};
use super::{AskButton, ReviewPane, ask_button, current, failed, is_fresh, is_reviewing};
use super::{review_pane, span, stop_label};

/// What the page of the task says of the review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewEntry {
    /// "Review in progress · Reviewer, 3 min".
    pub running: Option<String>,
    /// The name of the button that stops it.
    pub stop: String,
    /// "The review failed: …".
    pub failed: Option<String>,
    /// "Reviewer: 3 remarks, 1 of them serious.": it opens them.
    pub opinion: Option<String>,
    /// "Ask for a review", or "Start the review again".
    pub ask: Option<AskButton>,
}

/// `None`: nothing to say of a review, and none to ask for.
pub fn review_entry(
    task: &BoardTask,
    offer: Option<&ReviewOffer>,
    gate: Option<&RequestId>,
    now: Timestamp,
) -> Option<ReviewEntry> {
    let pane = review_pane(task, gate, None, None, now);
    let opinion = match pane {
        Some(ReviewPane::Opinion(_)) => current(task).and_then(|review| {
            let words = reviewer_words(review)?.text;
            Some(match is_fresh(review, gate) {
                true => words,
                false => format!("{words} {}", tr("ui.agent_review.before")),
            })
        }),
        _ => None,
    };
    let entry = ReviewEntry {
        running: running_bar(task, now),
        stop: stop_label(),
        failed: failed(task).filter(|_| pane == Some(ReviewPane::Failed)),
        opinion,
        ask: ask_button(task, offer.filter(|_| gate.is_some()), gate),
    };
    let nothing = entry.running.is_none()
        && entry.failed.is_none()
        && entry.opinion.is_none()
        && entry.ask.is_none();
    (!nothing).then_some(entry)
}

/// The words of the head of the PC, on one line. `None`: no review runs.
pub fn running_bar(task: &BoardTask, now: Timestamp) -> Option<String> {
    let head = head(task, None, now).filter(|_| is_reviewing(task))?;
    let who = head.beside.unwrap_or_default();
    Some(trf(
        "ui.agent_review.phone.bar",
        &[("what", head.title), ("who", who)],
    ))
}

/// "6 min": how long it read. Empty in the first minute.
pub fn review_time(review: &AgentReview, now: Timestamp) -> String {
    span(review, now)
}

/// The words under the remarks. Each list goes by the number of ticked ones, from none to all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickWords {
    /// "Have 2 remarks fixed".
    pub fix: Vec<String>,
    /// The title of the sheet: "Dismiss 2 remarks".
    pub dismiss: Vec<String>,
    /// "Dev gets the ticked remarks."
    pub hints: Vec<String>,
    /// For the remark that alone is not ticked: "The last one stays here."
    pub stays: Vec<(u32, String)>,
}

/// `None`: every remark was decided.
pub fn tick_words(task: &BoardTask, review: &AgentReview) -> Option<TickWords> {
    let open: Vec<u32> = review.open_remarks().map(|remark| remark.id).collect();
    if open.is_empty() {
        return None;
    }
    let who = worker(task).unwrap_or_else(|| tr("ui.agent_review.phone.the_agent"));
    let some = |none: &str, key: &str| {
        let words = (1..=open.len()).map(|n| trn(key, n));
        std::iter::once(tr(none)).chain(words).collect()
    };
    let hint = |ticked: usize| {
        let key = match ticked {
            0 => return tr("ui.agent_review.tick_one"),
            1 => "ui.agent_review.phone.gets_one",
            _ => "ui.agent_review.phone.gets",
        };
        let gets = trf(key, &[("who", who.clone())]);
        match open.len() - ticked {
            // One left has its own words, by its place.
            0 | 1 => gets,
            left => format!("{gets} {}", trn("ui.agent_review.phone.stay", left)),
        }
    };
    let stays = |(at, id): (usize, &u32)| {
        let key = match at {
            0 => "ui.agent_review.phone.stays_first",
            at if at + 1 == open.len() => "ui.agent_review.phone.stays_last",
            _ => "ui.agent_review.phone.stays_one",
        };
        (*id, tr(key))
    };
    Some(TickWords {
        fix: some("ui.agent_review.fix", "ui.agent_review.fix_n"),
        dismiss: some("ui.agent_review.dismiss", "ui.agent_review.dismiss_n"),
        hints: (0..=open.len()).map(hint).collect(),
        stays: open.iter().enumerate().map(stays).collect(),
    })
}
