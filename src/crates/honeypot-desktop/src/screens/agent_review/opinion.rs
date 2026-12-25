//! What the reviewer says: its summary, its remarks, and the three gestures on the ticked ones.
//! The thread and the guided review show the same.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::TaskId;
use honeypot_core::agent_review::RemarkSeverity;

use super::cards::{frame, head, running, small};
use super::{Act, call, state_of};
use crate::app::{CloseDialog, Shell};
use crate::screens::cut_notice;
use crate::screens::points::{self, field::Field};
use crate::screens::review::open_remark;
use honeypot_client::RemarkAction;
use honeypot_client::board::BoardTask;
use honeypot_ui::checkbox::tick;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review::{
    self as model, BecameOf, Opinion, RemarkActions, RemarkLink, RemarkRow, ReviewPane, Ticks,
};
use honeypot_view::points::{PointKey, reason};
use honeypot_view::viewmodel::TagKind;

/// The card of the review, beside the report.
pub fn card(
    shell: &Shell,
    task: &BoardTask,
    opinion: &Opinion,
    main: BtnKind,
    cx: &mut Context<Shell>,
) -> Div {
    frame()
        .gap_3()
        .child(head(opinion.title.clone(), opinion.by.clone()))
        .child(body(shell, task, opinion, main, cx))
}

/// The same in the review of the human, which has its own dark button. `None`: no agent reviewed
/// this task, or its review did not end.
pub fn in_review(shell: &Shell, task: &TaskId, cx: &mut Context<Shell>) -> Option<Div> {
    let task = shell.store.board_task(task)?;
    let ReviewPane::Opinion(opinion) = super::pane(shell, task)? else {
        return None;
    };
    Some(body(shell, task, &opinion, BtnKind::Secondary, cx))
}

/// The same with its frame, or the review that goes on.
pub fn review_card(shell: &Shell, task: &TaskId, cx: &mut Context<Shell>) -> Option<Div> {
    let task = shell.store.board_task(task)?;
    match super::pane(shell, task)? {
        ReviewPane::Running(now) => Some(running(&now)),
        ReviewPane::Failed => None,
        ReviewPane::Opinion(opinion) => Some(card(shell, task, &opinion, BtnKind::Secondary, cx)),
    }
}

/// The summary, the remarks and the gestures. `main`: how "Have them fixed" looks; not dark where
/// another button already is.
fn body(
    shell: &Shell,
    task: &BoardTask,
    opinion: &Opinion,
    main: BtnKind,
    cx: &mut Context<Shell>,
) -> Div {
    let notes = [&opinion.before, &opinion.fallback];
    let notes = notes.into_iter().flatten().map(|text| {
        small()
            .flex()
            .items_start()
            .gap(px(6.))
            .child(
                div()
                    .flex_none()
                    .pt(px(1.))
                    .child(icon(AppIcon::Info, ICON_SMALL)),
            )
            .child(div().min_w_0().child(text.clone()))
    });
    let summary = opinion
        .summary
        .clone()
        .map(|text| selectable(format!("review-said-{}", task.id), text));
    let rows = opinion
        .remarks
        .iter()
        .map(|row| remark(shell, task, row, cx));
    let rows = (!opinion.remarks.is_empty()).then(|| div().flex().flex_col().children(rows));
    let foot = opinion.actions.as_ref().map(|actions| {
        let foot = div()
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(14.))
            .border_t_1()
            .border_color(c(theme::BORDER));
        match shell
            .agent_review
            .of(&task.id)
            .and_then(|k| k.reason.as_ref())
        {
            Some(field) => foot.children(dismissing(shell, task, field, cx)),
            None => foot
                .child(gestures(shell, task, actions, main, cx))
                .child(small().child(actions.hint.clone())),
        }
        .children(state_of(shell, &task.id, Act::Decide).1.map(|why| {
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::DANGER))
                .child(why)
        }))
    });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .children(notes)
        .children(summary)
        .children(rows)
        .children(foot)
}

fn remark(shell: &Shell, task: &BoardTask, row: &RemarkRow, cx: &mut Context<Shell>) -> Div {
    let id = row.id;
    let open = row.became.is_none();
    let decided = state_of(shell, &task.id, Act::Decide).0;
    let mark = match open {
        true => {
            let owner = task.id.clone();
            let mark = tick(("remark-tick", id as usize), row.label.clone(), row.ticked)
                .mt(px(1.))
                .flex_none();
            let mark = if decided {
                disabled(mark)
            } else {
                mark.on_click(cx.listener(move |shell, _, _, cx| toggle(shell, &owner, id, cx)))
            };
            mark.into_any_element()
        }
        // Kept, so that the titles stay under each other.
        false => div().flex_none().size(px(16.)).into_any_element(),
    };
    let kind = match row.severity {
        RemarkSeverity::Grave => TagKind::Bad,
        _ => TagKind::Info,
    };
    let owner = task.id.clone();
    let title = div()
        .id(("remark-title", id as usize))
        .flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .flex_none()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(id.to_string()),
        )
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .child(row.title.clone()),
        )
        // The words tick the box too; the keyboard has the box.
        .when(open && !decided, |title| {
            title
                .cursor_pointer()
                .on_click(cx.listener(move |shell, _, _, cx| toggle(shell, &owner, id, cx)))
        });
    let text = row.text.clone().map(|text| {
        selectable(format!("remark-{}-{id}", task.id), text)
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
    });
    let place = row.link.as_ref().map(|one| link(task, id, one, cx));
    let unplaced = row.unplaced.clone().map(|text| small().child(text));
    let became = (row.became.as_ref()).map(|became| became_of(task, id, became, cx));
    div()
        .flex()
        .items_start()
        .gap(px(14.))
        .py_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(mark)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(title)
                        .child(tag(row.severity_word.clone(), kind)),
                )
                .children(text)
                .children(place)
                .children(unplaced)
                .children(became),
        )
}

/// An icon, then words that open something.
fn opens(
    id: SharedString,
    sign: AppIcon,
    text: String,
    hint: SharedString,
) -> (Div, Stateful<Div>) {
    let row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .text_size(theme::text_meta())
        .child(
            div()
                .flex_none()
                .child(icon_colored(sign, ICON_SMALL, theme::TEXT_SUBTLE)),
        );
    let label = format!("{text}. {hint}");
    let words = div()
        .id(id)
        .min_w_0()
        .rounded(theme::radius_tiny())
        .cursor_pointer()
        .underline()
        .role(Role::Link)
        .aria_label(label)
        .hover(|s| s.text_color(c(theme::TEXT_STRONG_MUTED)));
    (row, with_tooltip(focusable(words), hint).child(text))
}

fn link(task: &BoardTask, id: u32, link: &RemarkLink, cx: &mut Context<Shell>) -> Div {
    let (task, target) = (task.id.clone(), link.opens.clone());
    let (row, words) = opens(
        SharedString::from(format!("remark-place-{id}")),
        link.icon,
        link.text.clone(),
        link.hint.clone().into(),
    );
    row.child(words.on_click(cx.listener(move |shell, _, window, cx| {
        open_remark(shell, &task, target.clone(), window, cx);
    })))
}

fn became_of(task: &BoardTask, id: u32, became: &BecameOf, cx: &mut Context<Shell>) -> Div {
    let Some(point) = became.point else {
        return div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(icon_colored(became.icon, ICON_SMALL, theme::TEXT_SUBTLE).flex_none())
            .child(div().min_w_0().child(became.text.clone()));
    };
    let task = task.id.clone();
    let (row, words) = opens(
        SharedString::from(format!("remark-point-{id}")),
        became.icon,
        became.text.clone(),
        tr("ui.agent_review.became.open"),
    );
    row.child(words.on_click(cx.listener(move |shell, _, window, cx| {
        points::show(shell, &task, Some(PointKey::Shared(point)), window, cx);
    })))
}

/// What is ticked now on the review of this task.
fn ticks(shell: &Shell, task: &TaskId) -> Option<Ticks> {
    let review = shell.store.board_task(task)?.agent_review.as_deref()?;
    let kept = shell.agent_review.of(task);
    Some(Ticks::of(review, kept.and_then(|kept| kept.ticks.as_ref())))
}

fn toggle(shell: &mut Shell, task: &TaskId, remark: u32, cx: &mut Context<Shell>) {
    let Some(mut ticks) = ticks(shell, task) else {
        return;
    };
    ticks.toggle(remark);
    let kept = shell.agent_review.of_mut(task);
    if ticks.is_empty() {
        // The reason was about what is no longer ticked.
        kept.reason = None;
    }
    kept.ticks = Some(ticks);
    cx.notify();
}

fn gestures(
    shell: &Shell,
    task: &BoardTask,
    actions: &RemarkActions,
    main: BtnKind,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let still = !actions.ready || state_of(shell, &task.id, Act::Decide).0;
    let fix = card_button(button_with_icon(
        "remarks-fix",
        AppIcon::Send,
        actions.fix.clone(),
        main,
    ));
    let id = task.id.clone();
    let fix = match (still, main) {
        (true, BtnKind::Primary) => disabled_primary(fix),
        (true, _) => disabled(fix),
        (false, _) => fix.on_click(cx.listener(move |shell, _, window, cx| {
            decide(shell, &id, RemarkAction::Fix, window, cx);
        })),
    };
    let id = task.id.clone();
    let keep = card_button(button(
        "remarks-keep",
        actions.keep.clone(),
        BtnKind::Secondary,
    ));
    let keep = if still {
        disabled(keep)
    } else {
        keep.on_click(cx.listener(move |shell, _, window, cx| {
            decide(shell, &id, RemarkAction::KeepAsPoints, window, cx);
        }))
    };
    let id = task.id.clone();
    let dismiss = card_button(button(
        "remarks-dismiss",
        actions.dismiss.clone(),
        BtnKind::Ghost,
    ));
    let dismiss = if still {
        disabled(dismiss)
    } else {
        dismiss
            .track_focus(&shell.agent_review.dismiss)
            .on_click(cx.listener(move |shell, _, window, cx| {
                open_reason(shell, &id, window, cx);
            }))
    };
    let bar = div()
        .flex()
        .flex_wrap()
        .gap_2()
        .child(fix)
        .child(keep)
        .child(dismiss);
    let cut = shell.store.cut_for(&task.id).is_some();
    cut_notice::still("remarks-cut", bar, cut)
}

/// Asks why the ticked remarks are set aside. The answer is not needed.
pub(super) fn open_reason(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(field) = reason_field(shell, task, "", window, cx) else {
        return;
    };
    field.focus(window, cx);
    shell.agent_review.of_mut(task).reason = Some(field);
    cx.notify();
}

/// `None`: nothing is ticked, so there is nothing to give a reason for.
pub(super) fn reason_field(
    shell: &Shell,
    task: &TaskId,
    text: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Field> {
    let ticks = ticks(shell, task).filter(|ticks| !ticks.is_empty())?;
    let hint = model::dismiss_form(&ticks).placeholder;
    Some(Field::new(text, &hint, (1, 4), dismiss, window, cx))
}

/// In place of the three gestures: what is set aside, and why.
fn dismissing(
    shell: &Shell,
    task: &BoardTask,
    field: &Field,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let words = model::dismiss_form(&ticks(shell, &task.id)?);
    let save = card_button(button(
        "remarks-dismiss-save",
        words.save.clone(),
        BtnKind::Secondary,
    ));
    let sending = state_of(shell, &task.id, Act::Decide).0;
    let save = if sending {
        disabled(save)
    } else {
        save.on_click(cx.listener(|shell, _, window, cx| dismiss(shell, window, cx)))
    };
    let cancel = card_button(button(
        "remarks-dismiss-cancel",
        words.cancel.clone(),
        BtnKind::Ghost,
    ));
    let cancel = if sending {
        disabled(cancel)
    } else {
        cancel.on_click(cx.listener(|shell, _, window, cx| leave_reason(shell, window, cx)))
    };
    let form = div()
        .flex()
        .flex_col()
        .gap_2()
        .on_action(cx.listener(|shell, _: &CloseDialog, window, cx| {
            leave_reason(shell, window, cx);
        }))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(words.title.clone()),
        )
        .child(Field::frame().child(field.editor(&words.title)))
        .child(div().flex().gap_2().child(save).child(cancel));
    Some(form)
}

/// The keyboard goes back to the button that asked for the reason.
fn leave_reason(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    super::close(shell);
    window.focus(&shell.agent_review.dismiss, cx);
    cx.notify();
}

/// Enter in the field, or its button.
fn dismiss(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = super::on_screen(shell) else {
        return;
    };
    let field = shell.agent_review.of(&task).and_then(|k| k.reason.as_ref());
    let Some(written) = field.map(|field| field.written(cx)) else {
        return;
    };
    let reason = reason(&written.text);
    decide(shell, &task, RemarkAction::Dismiss { reason }, window, cx);
}

fn decide(
    shell: &mut Shell,
    task: &TaskId,
    action: RemarkAction,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let ids = ticks(shell, task)
        .map(|ticks| ticks.ids())
        .unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    let (count, said) = (ids.len(), action.clone());
    call(
        shell,
        task,
        Act::Decide,
        window,
        cx,
        move |client, task| client.decide_remarks(task, &ids, &action),
        move |shell, task, decided, window, cx| {
            let kept = shell.agent_review.of_mut(task);
            (kept.ticks, kept.reason) = (None, None);
            let words = model::decided_words(&decided, count, &said);
            points::say(shell, task, words, None, window, cx);
        },
    );
}
