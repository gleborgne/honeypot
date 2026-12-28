//! The decision buttons, pinned under the left column.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;

use super::answers::{ask_changes, decide, roll_back, verdict_rule};
use super::hand_edits;
use crate::app::Shell;
use crate::dictation;
use crate::screens::points;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::review_comments::sent_with_text;
use honeypot_view::viewmodel;

/// The tooltip of a decision button: what it does, then its key.
pub(super) fn button_tip(hint: &str, key: &str) -> Vec<SharedString> {
    vec![
        SharedString::from(hint.to_owned()),
        trf("ui.shortcut.key", &[("key", key.to_owned())]),
    ]
}

/// Rolling back asks for a second click and says what is lost.
pub(super) fn rollback_confirmation(
    shell: &Shell,
    review: &ReviewView,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let save = review.rollback.as_ref();
    let save = save.filter(|_| shell.review.confirm_rollback)?;
    let confirm = button(
        "review-rollback-confirm",
        tr("ui.review.rollback_confirm"),
        BtnKind::Danger,
    )
    .on_click(cx.listener(|this, _, window, cx| roll_back(this, window, cx)));
    let keep = button(
        "review-rollback-keep",
        tr("ui.review.rollback_keep"),
        BtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.review.confirm_rollback = false;
        cx.notify();
    }));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.review.rollback_title")),
            )
            .child(muted(trf(
                "ui.review.rollback_body",
                &[
                    ("label", viewmodel::checkpoint_label(&save.label)),
                    ("age", viewmodel::format_age(save.minutes_ago)),
                ],
            )))
            .children(hand_edits::set_aside(&review.code))
            .child(div().flex().flex_wrap().gap_2().child(confirm).child(keep)),
    )
}

/// The A key on a work with a blocker: what blocks, then an explicit answer. `confirm`: what
/// "Approve anyway" does.
pub(super) fn override_confirmation(
    shell: &Shell,
    review: &ReviewView,
    cx: &mut Context<Shell>,
    confirm: fn(&mut Shell, &mut Window, &mut Context<Shell>),
) -> Option<Div> {
    let viewmodel::QuickReview::Blocked { sentence } = verdict_rule(review) else {
        return None;
    };
    if !shell.review.confirm_override {
        return None;
    }
    let keep = button(
        "review-override-keep",
        tr("ui.review.override.keep"),
        BtnKind::Primary,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.review.confirm_override = false;
        cx.notify();
    }));
    let go = button_with_icon(
        "review-override-confirm",
        AppIcon::Check,
        tr("ui.review.approve_anyway"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, window, cx| confirm(this, window, cx)));
    let title = div()
        .font_weight(FontWeight::SEMIBOLD)
        .child(tr("ui.review.override.title"));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(title)
            .child(muted(trf(
                "ui.review.override.body",
                &[("point", sentence)],
            )))
            .child(div().flex().flex_wrap().gap_2().child(keep).child(go)),
    )
}

/// The decisions, pinned under the left column so they never scroll away.
pub(super) fn action_bar(
    shell: &Shell,
    review: &ReviewView,
    can_answer: bool,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let mut bar = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .px_5()
        .py_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE));
    if let Some(error) = &shell.review.message_error {
        bar = bar.child(
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::DANGER))
                .child(error.clone()),
        );
    }
    if !can_answer {
        return bar.child(muted(tr("ui.review.already_answered")));
    }
    if let Some(asks) = rollback_confirmation(shell, review, cx) {
        return bar.child(asks);
    }
    if let Some(answer) = &shell.review.fresh {
        return hand_edits::fresh_look(&review.code, answer, bar, window, cx);
    }
    bar = bar.children(hand_edits::block(shell, &review.code, window, cx));
    let comments = shell.review.comments.list.len();
    if comments > 0 {
        bar = bar.child(muted(sent_with_text(comments)));
    }
    let rule = verdict_rule(review);
    let anyway = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        decide(this, Answer::Approve, window, cx);
    };
    if let Some(asks) = override_confirmation(shell, review, cx, anyway) {
        return bar.child(asks);
    }
    bar = bar.children(points::leaving(shell, &review.task));
    if shell.review.asking_changes {
        return bar
            .child(super::heading(tr("ui.review.message")))
            .child(dictation::beside(
                &shell.review.comment,
                Textarea::new(&shell.review.comment),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        with_tooltip(
                            button_with_icon(
                                "review-send-changes",
                                AppIcon::Send,
                                tr("ui.review.send_changes"),
                                BtnKind::Primary,
                            ),
                            tr("ui.review.request_hint"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            decide(this, Answer::RequestChanges, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "review-changes-cancel",
                            tr("ui.review.cancel_changes"),
                            BtnKind::Ghost,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.review.asking_changes = false;
                            this.review.message_error = None;
                            cx.notify();
                        })),
                    ),
            );
    }
    // The main answer follows the agent reviewer: when it asks for changes, "Ask for changes"
    // leads and approving is still possible, as "Approve anyway". So do the human's own comments.
    let mut row = div().flex().flex_wrap().gap_2();
    for (which, kind) in viewmodel::review_buttons(rule.is_blocked() || comments > 0) {
        row =
            row.child(match which {
                viewmodel::ReviewButton::Approve | viewmodel::ReviewButton::ApproveAnyway => {
                    let label = if which == viewmodel::ReviewButton::Approve {
                        tr("ui.review.approve")
                    } else {
                        tr("ui.review.approve_anyway")
                    };
                    with_tooltip_lines(
                        button_with_icon("review-approve", AppIcon::Check, label, kind),
                        button_tip(&tr("ui.review.approve_hint"), "A"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        decide(this, Answer::Approve, window, cx)
                    }))
                }
                viewmodel::ReviewButton::RequestChanges => with_tooltip_lines(
                    button("review-changes", tr("ui.review.request_changes"), kind),
                    button_tip(&tr("ui.review.request_hint"), "R"),
                )
                .on_click(cx.listener(|this, _, window, cx| ask_changes(this, window, cx))),
            });
    }
    let reject = match &review.rollback {
        Some(_) => button_with_icon(
            "review-reject",
            AppIcon::Rollback,
            tr("ui.review.rollback"),
            BtnKind::Danger,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.review.confirm_rollback = true;
            cx.notify();
        })),
        None => with_tooltip(
            disabled(button_with_icon(
                "review-reject",
                AppIcon::Rollback,
                tr("ui.review.rollback"),
                BtnKind::Danger,
            )),
            tr("ui.review.rollback_none"),
        ),
    };
    let copy = crate::screens::pull_request::copy_icon(&review.task, cx);
    bar.child(row.items_center().child(reject).child(copy))
}
