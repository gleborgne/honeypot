//! The option "a review at the end" of a launch.

use honeypot_client::ReviewAtLaunch;
use honeypot_i18n::tr;

use super::asking::refusal;
use super::cost_words;
use crate::roles::{fallback_words, model_name};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtLaunch {
    /// "Ask for a review at the end".
    pub label: String,
    pub ticked: bool,
    /// "Claude, Sonnet": who would review.
    pub model: Option<String>,
    /// Where this model is chosen.
    pub model_hint: String,
    /// What the reviewer does and what comes after.
    pub detail: String,
    /// What the last ones cost. `None`: not known, or not ticked.
    pub cost: Option<String>,
    pub fallback: Option<String>,
    /// Nobody can review now: the box cannot be ticked.
    pub problem: Option<String>,
}

/// `chosen`: what the human just clicked, else their last answer for this project. `None`: the
/// service does not know these reviews.
pub fn at_launch(option: Option<&ReviewAtLaunch>, chosen: Option<bool>) -> Option<AtLaunch> {
    let option = option?;
    let who = &option.who;
    let can = who.reviewer.is_some();
    let ticked = can && chosen.unwrap_or(option.on);
    let cost = who.cost.as_ref().filter(|_| ticked);
    Some(AtLaunch {
        label: tr("ui.agent_review.at_launch"),
        ticked,
        model: who.reviewer.as_ref().map(model_name),
        model_hint: tr("ui.agent_review.at_launch.model"),
        detail: tr("ui.agent_review.at_launch.detail"),
        cost: cost.map(|cost| cost_words(Some(cost))),
        fallback: who.fallback.as_ref().map(fallback_words),
        problem: (!can).then(|| refusal("no_reviewer")),
    })
}

/// What the launch says of the review: what the box shows, also when nobody touched it. `None`:
/// no box, or one that cannot be ticked, which is not an answer to keep for the next launch.
pub fn launch_answer(option: Option<&ReviewAtLaunch>, chosen: Option<bool>) -> Option<bool> {
    let shown = at_launch(option, chosen)?;
    shown.problem.is_none().then_some(shown.ticked)
}
