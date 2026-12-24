//! What an answer sets off outside the PC, in words, and what to ask before it.

use honeypot_core::answered::{AnswerEffects, OutwardAction};
use honeypot_i18n::{tr, trf};

use crate::caller::Pc;
use crate::dto::Confirm;
use honeypot_client::Decision;

/// Asked of the service each time. When it cannot say, the worst is taken: the human confirms.
pub(crate) fn of(pc: &Pc<'_>, decision: &Decision) -> AnswerEffects {
    pc.answer_effects(&decision.execution, &decision.id)
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "what an answer sets off is not known");
            AnswerEffects {
                again: vec![OutwardAction::Unknown],
                next: vec![OutwardAction::Unknown],
                reject_ends: false,
                rejected: vec![OutwardAction::Unknown],
            }
        })
}

/// "Then the branch is pushed and the pull request opens."; `None` when nothing leaves.
pub(crate) fn sentence(actions: &[OutwardAction]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for action in actions {
        let part = tr(match action {
            OutwardAction::Push => "mobile_gateway.next.push",
            OutwardAction::PullRequest => "mobile_gateway.next.pull_request",
            OutwardAction::RunCommand => "mobile_gateway.next.command",
            OutwardAction::Unknown => "mobile_gateway.next.unknown",
        });
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    let last = parts.pop()?;
    let what = if parts.is_empty() {
        last
    } else {
        let first = parts.join(", ");
        trf(
            "mobile_gateway.next.and",
            &[("first", first), ("last", last)],
        )
    };
    Some(trf("mobile_gateway.next.then", &[("what", what)]))
}

/// What to ask before an answer that sets `actions` off. `button`: "Yes, approve".
pub(crate) fn confirm(actions: &[OutwardAction], button: &str) -> Option<Confirm> {
    let mut text = sentence(actions)?;
    if (actions.iter()).any(|a| matches!(a, OutwardAction::Push | OutwardAction::PullRequest)) {
        text = format!("{text} {}", tr("mobile_gateway.confirm.leaves"));
    }
    Some(Confirm {
        title: tr("mobile_gateway.confirm.title"),
        text,
        button: tr(button),
    })
}

/// What to ask before an answer that ends the run for good.
pub(crate) fn confirm_end(button: &str) -> Confirm {
    Confirm {
        title: tr("mobile_gateway.confirm.title"),
        text: tr("mobile_gateway.confirm.ends"),
        button: tr(button),
    }
}

/// [`confirm_end`], when a failure may still set `actions` off.
pub(crate) fn confirm_end_or(actions: &[OutwardAction], button: &str) -> Confirm {
    let end = confirm_end(button);
    match confirm(actions, button) {
        Some(also) => Confirm {
            text: format!(
                "{} {}",
                end.text,
                trf("mobile_gateway.confirm.or_fails", &[("then", also.text)])
            ),
            ..end
        },
        None => end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_i18n::use_locale_here;

    #[test]
    fn the_effects_read_as_one_sentence() {
        let _speak = use_locale_here("en");
        assert_eq!(sentence(&[]), None);
        assert_eq!(confirm(&[], "mobile_gateway.confirm.approve"), None);
        let both = [
            OutwardAction::Push,
            OutwardAction::Push,
            OutwardAction::PullRequest,
        ];
        let said = sentence(&both);
        assert_eq!(
            said.as_deref(),
            Some("Then the branch is pushed and the pull request opens.")
        );
        assert!(confirm(&[OutwardAction::Unknown], "mobile_gateway.confirm.approve").is_some());
    }
}
