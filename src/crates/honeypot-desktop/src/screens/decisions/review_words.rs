//! The words of a review outside the Review screen: what its buttons say, and what the reviewer
//! agent found.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review;
use honeypot_view::viewmodel::{self, Choice};

/// Is it a review after which nothing is left to run?
pub(super) fn ends_run(decision: &Decision) -> bool {
    matches!(
        decision.body,
        DecisionBody::DiffReview {
            last_step: true,
            ..
        }
    )
}

/// Is it the review of a task that changed no code?
pub fn is_unchanged(decision: &Decision) -> bool {
    viewmodel::quick_review_of(&decision.body) == Some(viewmodel::QuickReview::Unchanged)
}

/// What the reviewer agent found, or that no agent reviewed; nothing after an approval.
pub fn review_notice(shell: &Shell, decision: &Decision) -> Option<Div> {
    let rule = viewmodel::quick_review_of(&decision.body)?;
    let notice = agent_review::notice(shell.store.board_task(&decision.task), decision)?;
    Some(if rule.is_blocked() {
        div()
            .flex()
            .w_full()
            .gap_1p5()
            .text_color(c(theme::DANGER))
            .child(div().pt(px(2.)).flex_none().child(icon_colored(
                AppIcon::Failure,
                ICON_SMALL,
                theme::DANGER,
            )))
            .child(div().flex_1().min_w_0().child(notice))
    } else {
        muted(notice)
    })
}

/// The label of a button of a review outside the Review screen.
pub fn review_label(decision: &Decision, choice: Choice) -> SharedString {
    match viewmodel::quick_review_of(&decision.body) {
        Some(rule) if matches!(choice, Choice::OpenReview | Choice::ReadResult) => {
            rule.open_label().into()
        }
        _ => approve_label(decision),
    }
}

/// What that button does, for its tooltip.
pub fn review_tip(decision: &Decision, choice: Choice) -> SharedString {
    match viewmodel::quick_review_of(&decision.body) {
        Some(rule) if choice == Choice::OpenReview && rule.is_blocked() => {
            tr("ui.review.quick.see_blocker_tip")
        }
        Some(_) if choice == Choice::OpenReview => tr("ui.inbox.tip.review"),
        Some(_) if choice == Choice::ReadResult => tr("ui.inbox.tip.result"),
        _ => approve_tip(decision),
    }
}

/// The button that approves a review without opening it.
fn approve_label(decision: &Decision) -> SharedString {
    if is_unchanged(decision) {
        // Nothing to approve in code nobody wrote.
        tr(match ends_run(decision) {
            true => "ui.review.quick.close",
            false => "ui.review.quick.go_on",
        })
    } else if ends_run(decision) {
        tr("ui.review.quick.approve_close")
    } else {
        tr("ui.review.quick.approve")
    }
}

/// What that button does, for its tooltip.
fn approve_tip(decision: &Decision) -> SharedString {
    if is_unchanged(decision) {
        tr(match ends_run(decision) {
            true => "ui.review.quick.close_tip",
            false => "ui.review.quick.go_on_tip",
        })
    } else if ends_run(decision) {
        tr("ui.review.quick.approve_close_tip")
    } else {
        tr("ui.review.quick.approve_tip")
    }
}
