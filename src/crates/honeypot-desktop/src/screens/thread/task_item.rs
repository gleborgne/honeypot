//! One task in the column of the tasks. The more it needs the human, the more room it takes: a
//! card while it is in progress, one line once it waits for something else or is finished.

use std::time::Duration;

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::board::{counts, group_color, mono_label};
use crate::screens::task_tip::with_task_tip;
use crate::screens::{decisions, machine_notice, row_actions};
use honeypot_client::{Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, Tone, linked_text};
use honeypot_view::request_summary::tooltip_lines;
use honeypot_view::task_mark::{Mark, MarkLook, has_progress, mark, waiting_hint};
use honeypot_view::viewmodel::Choice;

/// Room of the mark, the same on a card and on a line: the titles are aligned.
const MARK: f32 = 20.;
/// Height of a task shown on one line.
const LINE: f32 = 32.;

pub(super) fn task_item(
    shell: &Shell,
    row: &Row,
    selected: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let item = match row.group {
        Group::YourTurn | Group::Moving | Group::Later => card(shell, row, selected, cx),
        Group::Waiting | Group::DoneToday | Group::DoneEarlier | Group::Closed => {
            line(shell, row, selected, cx)
        }
    };
    with_task_tip(item, row, shell, cx)
}

/// What a card and a line share: a click opens the task.
fn base(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    focusable(
        div()
            .id(format!("task-{}", row.task.id))
            .flex()
            .flex_none()
            .gap_2()
            .px(px(10.))
            .rounded(theme::radius())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
}

fn mark_view(shell: &Shell, row: &Row) -> Div {
    let Mark {
        icon: name,
        color,
        look,
    } = mark(row);
    let place = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(MARK));
    // Its machine does not answer: nobody knows whether the agent still works.
    if is_stale(shell, row) {
        return place.child(icon_colored(
            AppIcon::Unplug,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ));
    }
    match look {
        MarkLook::Still => place.child(icon_colored(name, ICON, color)),
        MarkLook::Disc => {
            place
                .rounded_full()
                .bg(c(color))
                .child(icon_colored(name, 13., theme::ON_ACCENT))
        }
        // Slow and few frames: it stays on screen as long as the agents work.
        MarkLook::Turning => place.child(
            icon_colored(name, ICON, color).with_animation(
                SharedString::from(format!("task-turns-{}", row.task.id)),
                Animation::new(Duration::from_millis(1600))
                    .repeat()
                    .with_max_fps(24.),
                |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
            ),
        ),
    }
}

fn is_stale(shell: &Shell, row: &Row) -> bool {
    let moves = matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting);
    moves && shell.store.silent_place(&row.task.id).is_some()
}

fn card(shell: &Shell, row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let yours = row.group == Group::YourTurn;
    let stale = is_stale(shell, row);
    let moving = row.group == Group::Moving;
    // On the human's side, how long it waits says more than the progress.
    let meta: Option<SharedString> = match row.group {
        Group::YourTurn => Some(trf("ui.board.since", &[("time", row.when.clone())])),
        Group::Moving => has_progress(row).then(|| row.progress.clone().into()),
        _ => Some(row.when.clone().into()),
    };
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .line_clamp(2)
                .text_ellipsis()
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.task.title.clone()),
        )
        .child(
            div()
                // A question may take two lines: it is what the human comes to read.
                .line_clamp(if yours { 2 } else { 1 })
                .text_ellipsis()
                .text_size(theme::text_secondary())
                .text_color(c(match row.tone {
                    _ if stale => theme::TEXT_SUBTLE,
                    Tone::Plain if yours => theme::TEXT,
                    Tone::Plain => theme::TEXT_STRONG_MUTED,
                    Tone::Alert => theme::DANGER,
                }))
                .child(row.sentence.clone()),
        )
        .children((!stale).then(|| permission_actions(row, cx)).flatten())
        .children((moving && has_progress(row)).then(|| {
            progress_bar(
                row.done,
                if stale {
                    theme::PLACEHOLDER
                } else {
                    group_color(row.group)
                },
            )
            .h(px(3.))
            .my_1()
        }))
        // Its own line: beside the project, the time and the icons its name would not fit.
        .children(
            machine_notice::dated_badge(&shell.store, &row.task.id)
                .map(|badge| div().flex().pt_1().pb_0p5().child(badge)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(mono_label(linked_text(&row.task)))
                .children(meta.map(|text| meta_text(text).flex_none()))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .ml_auto()
                        .children(moving.then(|| counts(&row.task)))
                        // The icons reach into the padding: the line stays as low as its text.
                        .child(row_actions::icons(shell, row, cx).my(px(-6.)).mr(px(-6.))),
                ),
        );
    let item = base(row, cx)
        .items_start()
        .py(px(10.))
        .child(mark_view(shell, row))
        .child(body);
    match (selected, row.group) {
        (true, _) => item.bg(c(theme::SURFACE)).border_color(c(theme::TEXT)),
        (false, Group::YourTurn) => item.bg(c(theme::SURFACE)).border_color(c(theme::ACCENT)),
        (false, Group::Moving) => item
            .bg(c(theme::SURFACE))
            .border_color(c(theme::BORDER))
            .hover(|s| s.border_color(c(theme::BORDER_STRONG))),
        (false, _) => item
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    }
}

/// One line: the action icons take the place of the time while the pointer is on it. The card
/// beside it says what the line leaves out.
fn line(shell: &Shell, row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let waiting = row.group == Group::Waiting;
    let group = SharedString::from(format!("task-line-{}", row.task.id));
    let end: SharedString = if waiting {
        waiting_hint(row).into()
    } else {
        row.when.clone().into()
    };
    let (icons, count) = row_actions::hover_icons(shell, row, &group, cx);
    let item = base(row, cx)
        .group(group.clone())
        .items_center()
        .h(px(LINE))
        .text_size(theme::text_secondary())
        .text_color(c(if waiting || selected {
            theme::TEXT
        } else {
            theme::TEXT_SUBTLE
        }))
        .child(mark_view(shell, row))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(row.task.title.clone()),
        )
        .children(machine_notice::sign(&shell.store, &row.task.id))
        .child(
            div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .h_full()
                // Room for the icons, which are drawn over the time.
                .min_w(px(count as f32 * ICON_BUTTON - 6.).max(px(0.)))
                .child(meta_text(end).group_hover(group, |s| s.opacity(0.)))
                .child(icons.absolute().top_0().bottom_0().right(px(-6.))),
        );
    if selected {
        item.bg(c(theme::SURFACE)).border_color(c(theme::TEXT))
    } else {
        item.border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
    }
}

fn meta_text(text: SharedString) -> Div {
    div()
        .whitespace_nowrap()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text)
}

/// The longest command a tooltip shows.
const TIP_LINES: usize = 12;
const TIP_WIDTH: usize = 110;

/// "Allow" and "Deny" under a permission request: the agent goes on without opening the task. The
/// tooltip of "Allow" holds the exact command.
fn permission_actions(row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let decision = row.decision.as_ref()?;
    let DecisionBody::Permission { command, .. } = &decision.body else {
        return None;
    };
    let mut tip = vec![tr("ui.board.ask.allow_tip")];
    tip.extend(
        tooltip_lines(command, TIP_WIDTH, TIP_LINES)
            .into_iter()
            .map(SharedString::from),
    );
    let act = |name: &str,
               label: SharedString,
               kind: BtnKind,
               choice: Choice,
               cx: &mut Context<Shell>| {
        let decision: Decision = decision.clone();
        button(format!("list-{name}-{}", row.task.id), label, kind).on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                decisions::run_choice(this, &decision, choice, window, cx);
            },
        ))
    };
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .py_1()
            .child(with_tooltip_lines(
                act(
                    "allow",
                    tr("ui.board.act.allow"),
                    BtnKind::Primary,
                    Choice::AllowOnce,
                    cx,
                ),
                tip,
            ))
            .child(act(
                "deny",
                tr("ui.board.act.deny"),
                BtnKind::Secondary,
                Choice::Deny,
                cx,
            ))
            .children((row.more > 0).then(|| muted(trn("ui.board.more", row.more)))),
    )
}
