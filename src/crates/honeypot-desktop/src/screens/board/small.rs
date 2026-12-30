//! The small cards of the Board: the tasks that wait by themselves, the finished ones, and the
//! closed ones. A title, and one line that says why, or what came out of it.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::card_head::told;
use super::preview::previewed;
use super::{Drawn, meta};
use crate::app::Shell;
use crate::screens::{machine_notice, row_actions};
use honeypot_core::KanbanColumn;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, SayKind, chips, sentence};
use honeypot_view::board_layout::small_columns;
use honeypot_view::task_mark::mark;

/// The line of the title: as high as the icons that come over its end.
const TITLE_LINE: f32 = 24.;

pub(super) fn grid(drawn: &Drawn, rows: &[Row], cx: &mut Context<Shell>) -> Div {
    let cards = rows
        .iter()
        .map(|row| previewed(card(drawn, row, cx), drawn, row, cx));
    div()
        .grid()
        .grid_cols(small_columns(drawn.page))
        .gap(px(14.))
        .children(cards.collect::<Vec<_>>())
}

fn hover_group(row: &Row) -> SharedString {
    format!("board-row-{}", row.task.id).into()
}

fn card(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let shell = drawn.shell;
    let task = &row.task;
    // What is over stays true, whether its machine answers or not.
    let waiting = row.group == Group::Waiting;
    let silent = shell.store.silent_place(&task.id).filter(|_| waiting);
    let shape = div()
        .id(format!("row-{}", task.id))
        .group(hover_group(row))
        .flex()
        .min_w_0()
        .gap(px(9.))
        .px(px(14.))
        .py(px(9.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(task.title.clone());
    let shape = match silent {
        Some(_) => machine_notice::stale(shape),
        None => shape.hover(|s| s.bg(c(theme::SURFACE_SOFT))),
    };
    let (sign, color) = match row.group {
        // The sign of the large card of the same task.
        Group::Finished => (AppIcon::CircleCheck, theme::SUCCESS),
        _ => {
            let mark = mark(row);
            (mark.icon, mark.color)
        }
    };
    focusable(shape)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(TITLE_LINE))
                .child(icon_colored(sign, ICON, color)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .line_height(px(TITLE_LINE))
                                .font_weight(FontWeight::MEDIUM)
                                .child(task.title.clone()),
                        )
                        .children(machine_notice::badge(&shell.store, &task.id))
                        .child(end(shell, row, cx)),
                )
                .children(silent.and_then(machine_notice::last_news))
                .children(second_line(drawn, row)),
        )
}

/// Why it waits; or what came out of it: its files, its document.
fn second_line(drawn: &Drawn, row: &Row) -> Option<Div> {
    let say = sentence(row, &drawn.scene);
    let given_up = row.task.column == KanbanColumn::Cancelled;
    // A forgotten point is said even in a finished task.
    let text = if let Some(warning) = honeypot_view::board::synthesis::warning(row) {
        StyledText::new(format!("{warning} · {}", say.short))
    } else if matches!(
        say.kind,
        SayKind::Said | SayKind::Result | SayKind::Decision
    ) || row.group == Group::Waiting
        || given_up
        || say.kind == SayKind::Wait
    {
        told(&say, theme::TEXT)
    } else {
        let chips = chips(row, &drawn.scene, say.kind);
        if chips.is_empty() {
            return None;
        }
        let words: Vec<String> = chips.into_iter().map(|chip| chip.text).collect();
        StyledText::new(words.join(" · "))
    };
    Some(
        div()
            .truncate()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text),
    )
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
        .child(
            meta(row.when.clone())
                .whitespace_nowrap()
                .group_hover(group.clone(), |s| s.opacity(0.)),
        )
        .when(count > 0, |end| {
            end.child(
                icons
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(-6.))
                    .rounded(theme::radius_small())
                    .group_hover(group, |s| s.bg(c(theme::SURFACE_SOFT))),
            )
        })
}
