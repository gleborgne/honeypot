//! The first line of the Board: what it shows, in words, and what narrows it.

use gpui_kit::*;

use super::Drawn;
use crate::app::Shell;
use crate::screens::{machine_filter, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Board;

/// How many tasks go on and wait; with a filter of the band, what it keeps. `all`: the tasks
/// before that filter.
pub(super) fn title(drawn: &Drawn, all: &Board) -> String {
    match drawn.shell.board.filter {
        Some(filter) => {
            let left = filter.item(all, &drawn.scene, drawn.visit);
            let count = left.map_or(0, |item| item.count);
            filter.title(count, drawn.visit, drawn.clock)
        }
        None => all.title(),
    }
}

pub(super) fn row(
    drawn: &Drawn,
    title: String,
    board: &Board,
    projects: Div,
    cx: &mut Context<Shell>,
) -> Div {
    let shell = drawn.shell;
    let everything = shell.board.filter.is_some().then(|| {
        tall(button_with_icon(
            "board-show-all",
            AppIcon::Close,
            tr("ui.since.show_all"),
            BtnKind::Secondary,
        ))
        .border_color(c(theme::TEXT))
        .bg(c(theme::SURFACE_MUTED))
        .on_click(cx.listener(|this, _, _, cx| {
            this.board.set_filter(None);
            cx.notify();
        }))
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .mr_1()
                .text_size(theme::text_page_title())
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(task_filter::field(shell, board, cx).w(px(260.)))
        .child(projects)
        .children(machine_filter::button(shell, false, cx))
        .children(everything)
        .children(nothing_waits(drawn, board).then(calm))
}

/// Work goes on and none of it needs the human. Never said while a filter hides tasks, nor when
/// nobody knows any more.
fn nothing_waits(drawn: &Drawn, board: &Board) -> bool {
    let shell = drawn.shell;
    let all = !shell.filter.is_on() && !task_filter::is_scoped(shell);
    let known = shell.board.filter.is_none() && drawn.cut.is_none();
    all && known && board.open() > 0 && board.your_turn.is_empty()
}

fn calm() -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(icon_colored(AppIcon::Check, ICON, theme::SUCCESS))
        .child(tr("ui.board.calm"))
}
