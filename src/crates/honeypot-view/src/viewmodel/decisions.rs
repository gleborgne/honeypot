//! What waits for the human: stall alerts, decision kinds and answer choices.

use honeypot_client::*;

use super::{circles_reason_with, quick_review_of};

/// Longest error excerpt in the one-line reason of a stuck-task alert.
const STALL_ERROR_CHARS: usize = 100;

/// First line of an error, at most [`STALL_ERROR_CHARS`] characters.
fn error_excerpt(error: &str) -> String {
    let line = error.lines().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or_default();
    if line.chars().count() <= STALL_ERROR_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(STALL_ERROR_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

pub(super) type TranslateFn<'a> = dyn Fn(&str, &[(&str, String)]) -> String + 'a;

/// The one sentence of a stall alert, in the language `translate` speaks. A detail the service
/// did not send falls back to a sentence without it.
pub fn stall_sentence_with(
    translate: &TranslateFn<'_>,
    rule: StallRule,
    details: &StallDetails,
) -> String {
    match rule {
        StallRule::NoProgress => match details.minutes {
            Some(minutes) => translate("ui.stall.no_progress", &[("minutes", minutes.to_string())]),
            None => translate("ui.stall.no_progress_plain", &[]),
        },
        StallRule::LongAction => match (details.minutes, &details.action) {
            (Some(minutes), Some(action)) => translate(
                "ui.stall.long_action",
                &[
                    ("minutes", minutes.to_string()),
                    ("action", error_excerpt(action)),
                ],
            ),
            _ => translate("ui.stall.long_action_plain", &[]),
        },
        StallRule::RepeatedError => {
            let count = details.count.unwrap_or(0).to_string();
            let excerpt = details.error.as_deref().map(error_excerpt);
            match excerpt.filter(|e| !e.is_empty()) {
                Some(error) => translate(
                    "ui.stall.repeated_error",
                    &[("count", count), ("error", error)],
                ),
                None => translate("ui.stall.repeated_error_plain", &[("count", count)]),
            }
        }
        StallRule::LoopNearMax => match (details.iteration, details.max_iterations) {
            (Some(iteration), Some(max)) => translate(
                "ui.stall.loop_near_max",
                &[
                    ("iteration", iteration.to_string()),
                    ("max", max.to_string()),
                ],
            ),
            _ => translate("ui.stall.loop_near_max_plain", &[]),
        },
        StallRule::GoesInCircles => {
            let reason = circles_reason_with(translate, details, true);
            translate("ui.stall.circles", &[("reason", reason)])
        }
    }
}

/// [`stall_sentence_with`] in the language of the UI.
pub fn stall_sentence(rule: StallRule, details: &StallDetails) -> String {
    stall_sentence_with(&honeypot_i18n::translate, rule, details)
}

/// The alerts of one task in one line: how many there are when there are several, then the first.
/// The number comes first: the end of a long sentence is cut on the board.
pub fn stalls_sentence(inbox: &[&Decision]) -> Option<String> {
    let mut alerts = inbox.iter().filter_map(|d| match &d.body {
        DecisionBody::StuckAlert { rule, details, .. } => Some(stall_sentence(*rule, details)),
        _ => None,
    });
    let first = alerts.next()?;
    match alerts.count() {
        0 => Some(first),
        others => {
            let count = honeypot_i18n::trn("ui.stall.count", others + 1);
            Some(format!("{count} · {first}"))
        }
    }
}

/// What each card shows, in order. The alerts of one task share a card, at the place of the
/// first: they are often the same trouble seen from several agents.
pub fn decisions_by_card(decisions: &[Decision]) -> Vec<Vec<Decision>> {
    let is_alert = |d: &Decision| matches!(d.body, DecisionBody::StuckAlert { .. });
    let mut cards: Vec<Vec<Decision>> = Vec::new();
    for decision in decisions {
        let of_task = cards
            .iter_mut()
            .find(|card| is_alert(&card[0]) && card[0].task == decision.task);
        match of_task {
            Some(card) if is_alert(decision) => card.push(decision.clone()),
            _ => cards.push(vec![decision.clone()]),
        }
    }
    cards
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionKind {
    Permission,
    Question,
    Plan,
    Diff,
    Failure,
    Proposal,
    Stuck,
}

pub fn decision_kind(decision: &Decision) -> DecisionKind {
    match decision.body {
        DecisionBody::Permission { .. } => DecisionKind::Permission,
        DecisionBody::Question { .. } => DecisionKind::Question,
        DecisionBody::PlanReview { .. } => DecisionKind::Plan,
        DecisionBody::DiffReview { .. } => DecisionKind::Diff,
        DecisionBody::StepFailure { .. } => DecisionKind::Failure,
        DecisionBody::TaskProposal { .. } => DecisionKind::Proposal,
        DecisionBody::StuckAlert { .. } => DecisionKind::Stuck,
    }
}

impl DecisionKind {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Permission => "ui.inbox.kind.permission",
            Self::Question => "ui.inbox.kind.question",
            Self::Plan => "ui.inbox.kind.plan",
            Self::Diff => "ui.inbox.kind.diff",
            Self::Failure => "ui.inbox.kind.failure",
            Self::Proposal => "ui.inbox.kind.proposal",
            Self::Stuck => "ui.inbox.kind.stuck",
        }
    }
}

/// One answer the human can give to a decision, in the order the card shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    AllowOnce,
    AllowProject,
    AllowAgent,
    Deny,
    /// One of the options of a question, by index.
    Option(usize),
    PauseTask,
    ApprovePlan,
    PlanChanges,
    OpenReview,
    /// Reads what a task without changed code leaves: its summary, or its last document.
    ReadResult,
    /// Approve without opening the review; closes the task too when nothing is left to run.
    ApproveReview,
    /// "Have the agents fix it": the failure (and the human's message) goes back to the run.
    FixIt,
    Retry,
    Skip,
    Abort,
    DismissProposal,
    /// Dismiss a stall alert until the situation changes.
    DismissAlert,
}

/// The answers of a decision, in display order.
pub fn decision_choices(body: &DecisionBody) -> Vec<Choice> {
    match body {
        DecisionBody::Permission { .. } => vec![
            Choice::AllowOnce,
            Choice::AllowProject,
            Choice::AllowAgent,
            Choice::Deny,
        ],
        DecisionBody::Question { options, .. } => (0..options.len())
            .map(Choice::Option)
            .chain([Choice::PauseTask])
            .collect(),
        DecisionBody::PlanReview { .. } => vec![Choice::ApprovePlan, Choice::PlanChanges],
        DecisionBody::DiffReview { .. } => {
            quick_review_of(body).map_or_else(Vec::new, |rule| rule.choices())
        }
        DecisionBody::StepFailure { .. } => {
            vec![Choice::FixIt, Choice::Retry, Choice::Skip, Choice::Abort]
        }
        DecisionBody::TaskProposal { .. } => vec![Choice::DismissProposal],
        DecisionBody::StuckAlert { .. } => vec![Choice::DismissAlert],
    }
}

/// How the button of a choice looks. The answer that moves the work on is Primary (dark), never
/// the amber accent: amber only marks what waits for the human.
pub fn choice_style(choice: Choice) -> crate::style::BtnKind {
    use crate::style::BtnKind;
    match choice {
        Choice::AllowOnce
        | Choice::ApprovePlan
        | Choice::OpenReview
        | Choice::ReadResult
        | Choice::FixIt => BtnKind::Primary,
        Choice::Deny | Choice::Abort => BtnKind::Danger,
        Choice::PauseTask | Choice::DismissProposal | Choice::DismissAlert => BtnKind::Ghost,
        _ => BtnKind::Secondary,
    }
}

#[cfg(test)]
mod tests;
