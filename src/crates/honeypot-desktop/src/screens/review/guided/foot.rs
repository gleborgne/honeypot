//! The bottom of the left column: what is left to look at, then the answers. What the service
//! refused, and what is written on two machines, is settled here too.

use gpui_kit::*;

use super::super::action_bar::{button_tip, override_confirmation, rollback_confirmation};
use super::super::answers::pending_request;
use super::decide::{self, Asked, press_approve, press_corrections};
use super::screen::Shown;
use super::{change, close};
use crate::app::Shell;
use crate::screens::decisions::sending;
use crate::screens::pickers::{self, Menu};
use crate::screens::{context_menu, cut_notice, pull_request, thread};
use honeypot_core::review_guide::RequestState;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::review::{Button, FootGesture, MenuLine, state_icon};

pub(super) fn frame() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(10.))
        .px_5()
        .py(px(14.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
}

pub(super) fn render(shell: &Shell, shown: &Shown, cx: &mut Context<Shell>) -> Div {
    let frame = frame().children(settling(shell, shown, cx));
    if is_sending(shell) {
        return frame;
    }
    if !shown.can_answer {
        return frame.child(muted(tr("ui.review.already_answered")));
    }
    if let Some(review) = shell.review.review.as_deref()
        && let Some(asks) = rollback_confirmation(shell, review, cx)
    {
        return frame.child(asks);
    }

    if let Some(review) = shell.review.review.as_deref()
        && let Some(asks) = override_confirmation(shell, review, cx, decide::approve_anyway)
    {
        return frame.child(asks);
    }

    // A judgement or the note being edited takes precedence over the batch.
    let mut foot = shown.foot.clone();
    if shown.request.as_ref().is_some_and(|request| {
        request.form.is_some()
            || request
                .main
                .iter()
                .any(|gesture| gesture.look == BtnKind::Primary)
    }) {
        foot.corrections.look = BtnKind::Secondary;
        foot.approve.look = BtnKind::Secondary;
    }
    let dark = foot.corrections.look == BtnKind::Primary;
    let redo = dark.then(|| state_icon(RequestState::Redo));
    let corrections = answer(
        "review-changes",
        redo,
        &foot.corrections,
        ("ui.review.request_hint", "R"),
    );
    let corrections = press(
        corrections,
        &foot.corrections,
        shown.cut,
        cx,
        press_corrections,
    );
    let approve = answer(
        "review-approve",
        // No tick over an agent that asks for changes: the longer words need its room too.
        (!dark && !foot.approve_anyway).then_some(AppIcon::Check),
        &foot.approve,
        ("ui.review.approve_hint", "A"),
    );
    let approve = press(approve, &foot.approve, shown.cut, cx, press_approve);
    let (first, second) = match dark {
        true => (corrections, approve),
        false => (approve, corrections),
    };
    let quiet = |text: String| {
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text)
    };
    let task = shell.review.task.as_ref();
    let remarks = task.and_then(|task| thread::unsent_remarks(shell, task));
    let opinion = foot.notice.clone().map(|text| {
        let whole = text.clone().into();
        with_tooltip(quiet(text).id("review-opinion").line_clamp(3), whole)
    });
    context_menu::by_right_click(frame, Menu::ReviewMore, cx)
        .children(opinion)
        .children(foot.text.clone().map(quiet))
        .children(remarks.map(quiet))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(if foot.approve_anyway { 4. } else { 8. }))
                .child(first)
                .child(second)
                .child(more(shell, &foot.other, &foot.menu, cx)),
        )
}

/// An answer, with its key in the tooltip, or why it is off.
fn answer(
    id: &'static str,
    icon: Option<AppIcon>,
    words: &Button,
    (hint, key): (&str, &str),
) -> Stateful<Div> {
    let made = match icon {
        Some(icon) => button_with_icon(id, icon, words.label.clone(), words.look),
        None => button(id, words.label.clone(), words.look),
    };
    let tip = match &words.why {
        Some(why) => vec![why.clone().into()],
        None => button_tip(&tr(hint), key),
    };
    with_tooltip_lines(card_button(made), tip)
}

fn press(
    made: Stateful<Div>,
    words: &Button,
    cut: bool,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    if words.why.is_some() {
        return disabled(made);
    }
    // While an opinion is on its way the button stays: the answer waits for it.
    match words.look {
        BtnKind::Primary => cut_notice::writing_main(made, cut, cx, act),
        _ => cut_notice::writing(made, cut, cx, act),
    }
}

/// The answer is given: on its way, or waiting for what is written to be saved.
pub(super) fn is_sending(shell: &Shell) -> bool {
    let open = shell.review.guided.open.as_ref();
    open.is_some_and(|open| open.sending || open.held.is_some())
}

/// The answer left: it cannot be taken back.
pub(super) fn left(shell: &Shell) -> bool {
    let open = shell.review.guided.open.as_ref();
    open.is_some_and(|open| open.sending)
}

/// The answer on its way, what the service refused, and what another device changed.
pub(super) fn settling(shell: &Shell, shown: &Shown, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let Some(open) = shell.review.guided.open.as_ref() else {
        return Vec::new();
    };
    let mut all = Vec::new();
    if is_sending(shell) {
        let request = pending_request(shell, &open.task);
        let line = request.and_then(|id| sending::busy_line(shell, id.as_str()));
        let line = line.unwrap_or_else(|| {
            let answer = match open.held {
                Some(Asked::Corrections) => tr("ui.review.request_changes"),
                // Approved already: the task is being closed.
                _ if open.over => tr("ui.close_task.button"),
                _ => tr("ui.guided.approve"),
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(32.))
                .child(spinner("review-held"))
                .child(trf("ui.sent.sending", &[("answer", answer.to_string())]))
        });
        // The panel of the corrections has its own.
        let cancel = (!open.sending && shown.panel.is_none()).then(|| {
            low(button(
                "review-held-cancel",
                tr("ui.review.cancel_changes"),
                BtnKind::Ghost,
            ))
            .on_click(cx.listener(|shell, _, window, cx| {
                close(shell, window, cx);
            }))
        });
        let line = div().flex().items_center().gap_2().child(line);
        all.push(line.children(cancel).into_any_element());
        return all;
    }
    if let Some((of, refusal)) = &shown.refusal {
        let of = *of;
        let buttons = refusal.buttons.iter().enumerate().map(|(n, one)| {
            let way = one.way;
            let kind = match n {
                0 => BtnKind::Primary,
                _ => BtnKind::Secondary,
            };
            low(button(("review-refusal", n), one.label.clone(), kind)).on_click(
                cx.listener(move |shell, _, window, cx| decide::go(shell, way, of, window, cx)),
            )
        });
        let buttons: Vec<_> = buttons.collect();
        all.push(notice(refusal.text.clone(), buttons).into_any_element());
    } else if let Some(conflict) = open.writing.conflict() {
        let take = low(button("review-take", conflict.take, BtnKind::Secondary)).on_click(
            cx.listener(|shell, _, window, cx| {
                // The notes of "do again" are not in the draft: they stay.
                shell
                    .review
                    .rewrite(window, cx, |writing| writing.take_other());
                cx.notify();
            }),
        );
        let keep = low(button("review-keep", conflict.keep, BtnKind::Secondary)).on_click(
            cx.listener(|shell, _, window, cx| {
                shell
                    .review
                    .rewrite(window, cx, |writing| writing.keep_mine());
                cx.notify();
            }),
        );
        all.push(notice(conflict.text, vec![take, keep]).into_any_element());
    } else if let Some(failure) = open.writing.failure() {
        let again = low(button(
            "review-save-again",
            failure.again,
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(|shell, _, _, cx| {
            // Saved a moment after the next draw.
            change(shell, cx, |open| open.writing.save_again());
        }));
        all.push(notice(failure.text, vec![again]).into_any_element());
    }
    all
}

pub(super) fn notice(text: String, buttons: Vec<Stateful<Div>>) -> Div {
    let words = div()
        .flex()
        .gap_2()
        .text_size(theme::text_secondary())
        .child(div().flex_none().pt(px(2.)).child(icon_colored(
            AppIcon::CircleAlert,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        )))
        .child(div().flex_1().min_w_0().child(text));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(words)
        .child(div().flex().flex_wrap().gap_2().children(buttons))
}

/// "…" and its menu, over the buttons.
fn more(shell: &Shell, label: &str, menu: &[MenuLine], cx: &mut Context<Shell>) -> Div {
    let open = shell.open_menu == Some(Menu::ReviewMore);
    let button = card_square(
        square_button(
            "review-more",
            AppIcon::More,
            vec![SharedString::from(label.to_owned())],
            SquareKind::Outline,
        )
        .aria_expanded(open),
    )
    .on_click(cx.listener(|shell, _, _, cx| pickers::toggle(shell, Menu::ReviewMore, cx)));
    let list = open.then(|| {
        let rows: Vec<_> = (menu.iter())
            .map(|line| {
                let kind = line.kind;
                let id = format!("review-menu-{kind:?}").to_lowercase();
                let row = pickers::choice_row(
                    SharedString::from(id),
                    line.icon,
                    line.label.clone(),
                    None,
                );
                let row = match line.danger {
                    true => row.text_color(c(theme::DANGER)),
                    false => row,
                };
                row.on_click(cx.listener(move |shell, _, window, cx| {
                    gesture(shell, kind, window, cx);
                }))
            })
            .collect();
        let list = pickers::menu_box("review-more-menu")
            .role(Role::Menu)
            .children(rows);
        if let Some(at) = context_menu::asked_at(shell, Menu::ReviewMore) {
            return context_menu::at_mouse(at, list);
        }
        div().absolute().right_0().top(px(-6.)).child(deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .snap_to_window_with_margin(px(8.))
                .child(list),
        ))
    });
    div().relative().flex_none().child(button).children(list)
}

fn gesture(shell: &mut Shell, kind: FootGesture, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_menu = None;
    match kind {
        FootGesture::CopyAsText => {
            if let Some(task) = shell.review.task.clone() {
                pull_request::open(shell, &task, window, cx);
            }
        }
        FootGesture::Rollback => shell.review.confirm_rollback = true,
    }
    cx.notify();
}
