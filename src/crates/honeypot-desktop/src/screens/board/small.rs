//! The small cards of the Board: the tasks that wait by themselves, the finished ones, and the
//! closed ones, which are plain lines in the same columns.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{mono_label, noted};
use crate::app::Shell;
use crate::screens::task_tip::with_task_tip_under;
use crate::screens::{machine_notice, row_actions};
use honeypot_core::KanbanColumn;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trn;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, linked_text};
use honeypot_view::board_layout::small_columns;
use honeypot_view::task_mark::mark;

/// The line of the title: as high as the icons that come over its end.
const TITLE_LINE: f32 = 24.;

pub(super) fn grid(shell: &Shell, rows: &[Row], content: f32, cx: &mut Context<Shell>) -> Div {
    let mut cards = div().grid().grid_cols(small_columns(content)).gap_3();
    for row in rows {
        let view = match row.group {
            Group::Closed => closed(shell, row, cx),
            _ => card(shell, row, cx),
        };
        cards = cards.child(with_task_tip_under(view, row, shell, cx));
    }
    cards
}

fn base(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    focusable(
        div()
            .id(format!("row-{}", row.task.id))
            .group(hover_group(row))
            .flex()
            .min_w_0()
            .gap_3()
            .px_4()
            .rounded(theme::radius())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TITLE_LINE))
            .child({
                let mark = mark(row);
                icon_colored(mark.icon, ICON, mark.color)
            }),
    )
}

fn hover_group(row: &Row) -> SharedString {
    format!("board-row-{}", row.task.id).into()
}

fn card(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let waiting = row.group == Group::Waiting;
    // A finished task is in the group that says so; only a cancelled one needs the word.
    let says = waiting || row.task.column == KanbanColumn::Cancelled;
    // What is over stays true, whether its machine answers or not.
    let silent = shell.store.silent_place(&row.task.id).filter(|_| waiting);
    let shape = base(row, cx)
        .py_3()
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)));
    let shape = match silent {
        Some(_) => machine_notice::stale(shape),
        None => shape,
    };
    shape
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .line_height(px(TITLE_LINE))
                        .line_clamp(2)
                        .text_ellipsis()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(row.task.title.clone()),
                )
                .children(says.then(|| {
                    div()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(row.sentence.clone())
                }))
                .child(div().flex_1())
                .children(silent.and_then(machine_notice::last_news))
                .child(leaves(shell, row)),
        )
        .child(end(shell, row, cx))
}

/// The project, then what the task holds: its documents and its worktrees.
fn leaves(shell: &Shell, row: &Row) -> Div {
    let task = &row.task;
    // A task that waits still needs them: only a finished one keeps them.
    let worktrees = match row.group {
        Group::Waiting => "ui.board.worktrees",
        _ => "ui.board.kept",
    };
    let documents = task.documents.count;
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .child(mono_label(linked_text(task)))
        .children(machine_notice::badge(&shell.store, &task.id))
        .children(
            (documents > 0).then(|| noted(AppIcon::FileRead, trn("ui.board.documents", documents))),
        )
        .children(
            (task.worktrees > 0).then(|| noted(AppIcon::Branch, trn(worktrees, task.worktrees))),
        )
}

fn closed(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    base(row, cx)
        .py_1p5()
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_3()
                .h(px(TITLE_LINE))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(row.task.title.clone()),
                )
                .child(mono_label(linked_text(&row.task)).flex_shrink_0())
                .children(machine_notice::badge(&shell.store, &row.task.id)),
        )
        .child(end(shell, row, cx))
}

/// Since when. Under the pointer, or for the keyboard, the action icons take its place.
fn end(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let group = hover_group(row);
    let (icons, count) = row_actions::hover_icons(shell, row, &group, cx);
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_end()
        .h(px(TITLE_LINE))
        .when(count > 0, |end| end.min_w(px(count as f32 * ICON_BUTTON)))
        .child(
            muted(row.when.clone())
                .whitespace_nowrap()
                .group_hover(group, |s| s.opacity(0.)),
        )
        .child(icons.absolute().top_0().bottom_0().right(px(-6.)))
}
