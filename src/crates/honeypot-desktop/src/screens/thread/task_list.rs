//! The column of the tasks, and J / K to move in it.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::board;
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::{counts, group_color, mono_label, projects_text};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row, Tone};

actions!(thread, [NextTask, PreviousTask]);

/// J / K: the next or the previous task. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("TaskList && !Input");
    vec![
        KeyBinding::new("j", NextTask, ctx),
        KeyBinding::new("k", PreviousTask, ctx),
    ]
}

fn move_selection(shell: &mut Shell, step: isize, window: &mut Window, cx: &mut Context<Shell>) {
    let tasks: Vec<TaskId> = listed(shell, &board(shell, true))
        .into_iter()
        .flat_map(|(_, rows)| rows.into_iter().map(|row| row.task.id))
        .collect();
    let at = shell
        .cockpit
        .selected
        .as_ref()
        .and_then(|s| tasks.iter().position(|t| t == s));
    let next = match at {
        Some(ix) => ix.saturating_add_signed(step),
        None => 0,
    };
    if let Some(task) = tasks.get(next).filter(|_| at != Some(next)) {
        shell.open_task(task, window, cx);
    }
}

/// The unfolded parts of the list, in display order.
pub(super) fn listed(shell: &Shell, board: &Board) -> Vec<(ListPart, Vec<Row>)> {
    let rows = |groups: &[Group]| -> Vec<Row> {
        groups
            .iter()
            .flat_map(|group| board.rows(*group).to_vec())
            .collect()
    };
    let mut parts = vec![(
        ListPart::Open,
        rows(&[Group::YourTurn, Group::Moving, Group::Waiting]),
    )];
    if shell.thread.show_later {
        parts.push((ListPart::Later, rows(&[Group::Later])));
    }
    if shell.thread.show_done {
        parts.push((
            ListPart::Done,
            rows(&[Group::DoneToday, Group::DoneEarlier]),
        ));
    }
    parts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListPart {
    Open,
    Later,
    Done,
}

/// Unfolds the part of the list that holds the task just opened, and scrolls to it. `titles`:
/// the titles of the parts are lines of the list too, folded or not.
pub(super) fn reveal(shell: &mut Shell, board: &Board, titles: bool) {
    let Some(task) = shell
        .cockpit
        .selected
        .clone()
        .filter(|_| shell.thread.reveal)
    else {
        return;
    };
    let holds = |groups: &[Group]| {
        groups
            .iter()
            .any(|group| board.rows(*group).iter().any(|row| row.task.id == task))
    };
    shell.thread.show_later |= holds(&[Group::Later]);
    shell.thread.show_done |= holds(&[Group::DoneToday, Group::DoneEarlier]);
    let mut line = 0;
    for (part, rows) in listed(shell, board) {
        line += match part {
            _ if !titles => 0,
            ListPart::Open => 0,
            ListPart::Later => usize::from(!board.later.is_empty()),
            ListPart::Done => {
                let folded_later = !shell.thread.show_later && !board.later.is_empty();
                1 + usize::from(folded_later)
            }
        };
        if let Some(ix) = rows.iter().position(|row| row.task.id == task) {
            shell.thread.list_scroll.scroll_to_item(line + ix);
            shell.thread.reveal = false;
            return;
        }
        line += rows.len();
    }
}

pub(super) fn task_list(shell: &mut Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    let board = board(shell, true);
    reveal(shell, &board, true);
    let mut parts = listed(shell, &board);
    let mut take = |part: ListPart| {
        parts
            .iter()
            .position(|(p, _)| *p == part)
            .map(|ix| parts.swap_remove(ix).1)
            .unwrap_or_default()
    };
    let (open, later, done) = (
        take(ListPart::Open),
        take(ListPart::Later),
        take(ListPart::Done),
    );
    let selected = shell.cockpit.selected.clone();
    let mut list = div()
        .id("task-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .gap_0p5()
        .px_3()
        .pb_4()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.list_scroll);
    let item = |row: &Row, cx: &mut Context<Shell>| {
        task_item(row, selected.as_ref() == Some(&row.task.id), cx)
    };
    for row in &open {
        list = list.child(item(row, cx));
    }
    let later_count = board.later.len();
    if later_count > 0 {
        list = list.child(
            list_fold(
                "list-later",
                AppIcon::Later,
                tr("ui.thread.list.later"),
                later_count,
                shell.thread.show_later,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.show_later = !this.thread.show_later;
                cx.notify();
            })),
        );
        for row in &later {
            list = list.child(item(row, cx));
        }
    }
    let done_count = board.done_today.len() + board.done_earlier.len();
    if done_count > 0 {
        list = list.child(
            list_fold(
                "list-done",
                AppIcon::Check,
                tr("ui.thread.list.done"),
                done_count,
                shell.thread.show_done,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.show_done = !this.thread.show_done;
                cx.notify();
            })),
        );
        for row in &done {
            list = list.child(item(row, cx));
        }
    }
    frame(shell, width, cx)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .pt_4()
                .pb_3()
                .child(shell.project_filter(false, cx))
                .child(
                    square_button(
                        "tasks-fold",
                        AppIcon::PanelFold,
                        vec![tr("ui.thread.list.fold")],
                        SquareKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        prefs::set_tasks_folded(true);
                        this.thread.reveal = true;
                        cx.notify();
                    })),
                ),
        )
        .child(list)
}

/// The column of the tasks, wide or folded: J and K work in it.
pub(super) fn frame(shell: &Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .key_context("TaskList")
        .track_focus(&shell.thread.focus)
        .on_action(
            cx.listener(|this, _: &NextTask, window, cx| move_selection(this, 1, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &PreviousTask, window, cx| move_selection(this, -1, window, cx)),
        )
}

/// "For later 4": opens the part of the list under it.
fn list_fold(
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    count: usize,
    open: bool,
) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .mt_1()
            .px_3()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .child(icon(name, ICON_SMALL))
    .child(div().flex_1().child(label))
    .child(muted(count.to_string()))
}

fn task_item(row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let running = matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting);
    let mut item = focusable(
        div()
            .id(format!("task-{}", task.id))
            .flex()
            .flex_none()
            .flex_col()
            .gap_0p5()
            .px_3()
            .py(px(10.))
            .rounded(theme::radius())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(status_dot(Some(group_color(row.group))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .children(running.then(|| {
                div()
                    .flex_none()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(row.progress.clone())
            })),
    )
    .child(
        div()
            .pl(px(17.))
            .truncate()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(match row.tone {
                Tone::Plain => theme::TEXT_STRONG_MUTED,
                Tone::Alert => theme::DANGER,
            }))
            .child(row.sentence.clone()),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pl(px(17.))
            .child(mono_label(projects_text(task)))
            .children(running.then(|| counts(task))),
    );
    item = if selected {
        item.bg(c(theme::SURFACE)).border_color(c(theme::TEXT))
    } else {
        item.border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    item
}
