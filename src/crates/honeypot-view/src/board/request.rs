//! What waits for the human, and what its card says.

use jiff::Timestamp;

use super::row::first_line;
use crate::request_summary::permission_sentence;
use crate::team::team_ask;
use crate::viewmodel;
use honeypot_client::{Decision, DecisionBody};
use honeypot_i18n::{tr, trf, trn};

/// The request holds the work until the human answers. Not a proposal or a stall alert (nothing
/// waits for them), nor a question the concierge still looks at, nor a review of what an agent
/// is changing again.
pub fn needs_you(decision: &Decision, now: Timestamp) -> bool {
    !matches!(
        decision.body,
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. }
    ) && !decision.agent_at_work
        && decision.concierge_until.is_none_or(|until| until <= now)
}

/// What the human reads on the card of a request.
pub fn decision_text(decision: &Decision) -> String {
    if let Some(ask) = team_ask(&decision.body) {
        return ask.sentence();
    }
    let text: String = match &decision.body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
            tool,
            input,
        } => permission_sentence(agent, tool, input, command, reason),
        DecisionBody::Question { text, .. } => text.trim().to_owned(),
        DecisionBody::PlanReview { steps, .. } => match steps.len() {
            0 => tr("ui.board.ask.plan"),
            n => trn("ui.board.ask.plan_steps", n),
        },
        DecisionBody::DiffReview {
            unchanged: true, ..
        } if viewmodel::quick_review_of(&decision.body)
            == Some(viewmodel::QuickReview::Unchanged) =>
        {
            tr("ui.board.say.result")
        }
        DecisionBody::DiffReview {
            summary, verdict, ..
        } => {
            let rule = viewmodel::quick_review(verdict.as_ref());
            let summary = match summary.trim() {
                "" => tr("ui.board.say.review"),
                summary => summary.to_owned(),
            };
            match rule.notice() {
                Some(blocker) if rule.is_blocked() => blocker,
                Some(notice) => format!("{notice} {summary}"),
                None => summary,
            }
        }
        DecisionBody::StepFailure { error, .. } => {
            trf("ui.board.ask.failure", &[("error", first_line(error))])
        }
        DecisionBody::TaskProposal { title, .. } => title.clone(),
        DecisionBody::StuckAlert { rule, details, .. } => viewmodel::stall_sentence(*rule, details),
    };
    // One flowing sentence: a card has room for two lines.
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
