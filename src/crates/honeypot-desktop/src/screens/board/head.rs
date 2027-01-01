//! The first line of the Board: what it shows, in words, and what narrows it.

use gpui_kit::*;

use super::Drawn;
use crate::app::Shell;
use crate::screens::{machine_filter, task_filter, thread, to_try};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented_icons;
use honeypot_view::board::{Board, list, needs_watch};
use honeypot_view::board_layout::is_tight;

/// How many tasks go on and wait; with a filter of the band, what it keeps. `all`: the tasks
/// before that filter. The second part is written small.
pub(super) fn title(drawn: &Drawn, all: &Board) -> (String, Option<String>) {
    let store = &drawn.shell.store;
    if store.board_on_its_way() {
        // "No task" would be false. Nothing at first: most of the time it is there at once.
        let felt = store.since.elapsed() >= thread::waiting::PATIENCE;
        let title = felt.then(|| tr("ui.project.loading"));
        return (title.unwrap_or_default().to_string(), None);
    }
    match drawn.shell.board.filter {
        // A filter with nothing left says so in place of the tasks.
        filter if drawn.shell.board.list => {
            let kept = list::title(all, filter, &drawn.scene, drawn.visit);
            kept.map_or_else(|| all.heading(), |kept| (kept, None))
        }
        Some(filter) => {
            let left = filter.item(all, &drawn.scene, drawn.visit);
            let count = left.map_or(0, |item| item.count);
            (filter.title(count, drawn.visit, drawn.clock), None)
        }
        None => all.heading(),
    }
}

pub(super) fn row(
    drawn: &Drawn,
    (title, of): (String, Option<String>),
    board: &Board,
    projects: Option<Div>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let shell = drawn.shell;
    let as_list = shell.board.list;
    let empty = as_list && {
        let found = shell
            .board
            .filter
            .map(|f| f.item(board, &drawn.scene, drawn.visit));
        found.is_some_and(|found| found.is_none())
    };
    let everything = (shell.board.filter.is_some() && !empty).then(|| {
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
                .flex()
                .items_center()
                .min_w_0()
                .mr_1()
                .gap_3()
                .child(
                    div()
                        .font_family(theme::display())
                        .text_size(theme::text_page_title())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .children(of.map(|of| {
                    div()
                        .flex_none()
                        .text_size(theme::text_lead())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(of)
                })),
        )
        .child(search(drawn, board, window, cx))
        .children(projects)
        .children(machine_filter::button(shell, false, cx))
        .children(everything)
        .children(nothing_waits(drawn, board).then(calm))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .ml_auto()
                .children(to_try::entry(shell, cx))
                .child(segmented_icons(
                    "board-view",
                    as_list,
                    &[
                        (false, AppIcon::ViewCards, tr("ui.list.cards")),
                        (true, AppIcon::ViewList, tr("ui.list.list")),
                    ],
                    cx,
                    |this: &mut Shell, list, _, cx| {
                        this.board.set_list(list);
                        cx.notify();
                    },
                )),
        )
}

/// The field of the words; one button on a narrow page, until it is used.
fn search(drawn: &Drawn, board: &Board, window: &mut Window, cx: &mut Context<Shell>) -> Div {
    let shell = drawn.shell;
    let used = shell.filter.is_on() || shell.filter.has_keyboard(window, cx);
    let (room, width) = if shell.board.list {
        (list::is_wide(drawn.page), 240.)
    } else {
        (!is_tight(drawn.page), 260.)
    };
    if room || used {
        return task_filter::field(shell, board, cx).w(px(width));
    }
    let button = square_button(
        "board-search",
        AppIcon::Search,
        vec![tr("ui.list.search")],
        SquareKind::Outline,
    );
    div().child(button.on_click(cx.listener(|this, _, window, cx| {
        this.filter.take_keyboard(window, cx);
        cx.notify();
    })))
}

/// Work goes on and none of it needs the human. Never said while a filter hides tasks, nor when
/// nobody knows any more.
fn nothing_waits(drawn: &Drawn, board: &Board) -> bool {
    let shell = drawn.shell;
    let all = !shell.filter.is_on() && !task_filter::is_scoped(shell);
    let known = shell.board.filter.is_none() && drawn.cut.is_none();
    let calm = board.watched().is_empty() && !board.pinned.iter().any(needs_watch);
    all && known && board.open() > 0 && board.your_turn.is_empty() && calm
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
