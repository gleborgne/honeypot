//! What waits for the human: stall alerts, decision kinds and answer choices.

use honeypot_client::*;

use super::quick_review;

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

type TranslateFn<'a> = dyn Fn(&str, &[(&str, String)]) -> String + 'a;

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
    }
}

/// [`stall_sentence_with`] in the language of the UI.
pub fn stall_sentence(rule: StallRule, details: &StallDetails) -> String {
    stall_sentence_with(&honeypot_i18n::translate, rule, details)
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
        DecisionBody::DiffReview { verdict, .. } => quick_review(verdict.as_ref()).choices(),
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
        Choice::AllowOnce | Choice::ApprovePlan | Choice::OpenReview | Choice::FixIt => {
            BtnKind::Primary
        }
        Choice::Deny | Choice::Abort => BtnKind::Danger,
        Choice::PauseTask | Choice::DismissProposal | Choice::DismissAlert => BtnKind::Ghost,
        _ => BtnKind::Secondary,
    }
}

#[cfg(test)]
mod tests;
