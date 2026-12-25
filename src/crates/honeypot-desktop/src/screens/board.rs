//! The Board ("Tableau"): every task at a glance, in groups that fold. What waits for the human
//! comes first, as cards that take the answer on the spot; then the work in progress, in large cards
//! when only a few tasks move, and the finished tasks in small ones. Every group takes the whole
//! width. The tasks kept for later stay out of the way, in a drawer at the bottom.
//! The groups, sentences and numbers come from `honeypot_view::board`.

use std::collections::HashSet;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::prefs;
use crate::screens::task_filter::{self, is_open};
use crate::screens::{
    concierge, decision_queue, gauge, group_actions, machine_filter, machine_notice, new_task,
};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::layout::{viewport_height, viewport_width};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row};
use honeypot_view::board_layout::{filled_columns, large_columns, page_side};
use honeypot_view::board_top::page_gap;
use honeypot_view::dependents::{Sort, sort_by_held};

mod cards;
mod fit;
mod groups;
mod held;
mod large;
mod later;
mod small;

pub use cards::card_actions;
pub use fit::Ruler;
pub use groups::{group_color, group_heading, list_heading};
pub use held::links as held_links;
pub use later::proposal_view;

pub struct BoardState {
    scroll: ScrollHandle,
    /// The list of the drawer "For later".
    later_scroll: ScrollHandle,
    fit: fit::Fit,
    /// The cards that list the tasks they hold.
    held_open: HashSet<TaskId>,
}

impl Default for BoardState {
    fn default() -> Self {
        let scroll = ScrollHandle::default();
        Self {
            fit: fit::Fit::new(scroll.clone()),
            scroll,
            later_scroll: ScrollHandle::default(),
            held_open: HashSet::new(),
        }
    }
}

/// The tasks the Board shows, in its order: the ones the filters keep, sorted as chosen. The queue
/// of the decisions follows it.
pub fn visible(shell: &Shell) -> Board {
    let mut board = task_filter::filtered(shell);
    if prefs::your_turn_sort() == Sort::Unblocks {
        sort_by_held(&mut board.your_turn, &shell.store.board);
    }
    board
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let board = visible(shell);
    let width = viewport_width(window);
    let side = page_side(width);
    let content = width - 2. * side;

    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(24.))
        .gap_y_2()
        .child(
            div()
                .min_w_0()
                .text_size(theme::text_page_title())
                .font_weight(FontWeight::SEMIBOLD)
                .child(board.title()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(task_filter::field(shell, &board, cx).w(px(280.)))
                .child(shell.project_filter(false, cx))
                .children(machine_filter::button(shell, false, cx)),
        )
        .children(nothing_waits(shell, &board).then(calm));
    // Under the title, and in the same child of the page: the ruler counts them.
    let head = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(head)
        .children(decision_queue::summary(shell, cx))
        .children(gauge::board_notice(shell, cx))
        .children(machine_notice::board_bands(shell, cx));

    let first = if is_open(shell, &board, Group::YourTurn) {
        let cards = board.rows(Group::YourTurn).len();
        cards.min(usize::from(filled_columns(content, cards)))
    } else {
        0
    };
    let digest = shell
        .board
        .fit
        .settle(shell.store.concierge.as_ref(), first, window);
    let ruler = shell.board.fit.ruler.clone();
    let panel = digest
        .view
        .and_then(|view| concierge::home_panel(shell, &view, digest.folded, &ruler, cx));

    let gap = page_gap(viewport_height(window));
    let work = 1 + usize::from(panel.is_some());
    let mut page = ruler
        .page(div(), work)
        .flex()
        .flex_col()
        .gap(px(gap))
        .px(px(side))
        .pt(px(gap))
        .pb(px(40.))
        .child(head)
        .children(panel);

    for group in Group::ALL {
        let rows = board.rows(group);
        // "For later" is the drawer under the page.
        if group == Group::Later || rows.is_empty() {
            continue;
        }
        let tools = (group == Group::YourTurn).then(|| your_turn_tools(shell, rows, cx));
        let open = is_open(shell, &board, group);
        let more = group_actions::more(shell, group, cx);
        let body = open.then(|| match group {
            Group::YourTurn => cards::grid(shell, rows, content, &ruler, cx),
            Group::Moving => match large_columns(content, rows.len()) {
                Some(columns) => large::grid(shell, rows, columns, cx),
                None => cards::grid(shell, rows, content, &ruler, cx),
            },
            _ => small::grid(shell, rows, content, cx),
        });
        page = page.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x_4()
                        .gap_y_2()
                        .child(
                            group_heading(group, rows.len(), open, more, cx)
                                .text_size(theme::text_heading()),
                        )
                        .children(tools),
                )
                .children(body),
        );
    }
    if board == Board::default() {
        page = page.child(empty(shell, cx));
    }

    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("board")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&shell.board.scroll)
                .when(digest.waiting, |board| {
                    let settle = |this: &mut Shell, window: &Window, cx: &mut Context<Shell>| {
                        if this.board.fit.free(window) {
                            cx.notify();
                        }
                    };
                    board
                        .on_mouse_move(cx.listener(move |this, _, window, cx| {
                            settle(this, window, cx);
                        }))
                        .on_hover(cx.listener(move |this, _, window, cx| settle(this, window, cx)))
                })
                .child(page),
        )
        .children(later::drawer(shell, &board, side, content, cx))
        .into_any_element()
}

/// Work goes on and none of it needs the human. Never said while a filter hides tasks.
fn nothing_waits(shell: &Shell, board: &Board) -> bool {
    let all = !shell.filter.is_on() && !task_filter::is_scoped(shell);
    all && board.open() > 0 && board.your_turn.is_empty()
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

/// The order of the cards, then the two ways to handle them together: none answers for the human.
fn your_turn_tools(shell: &Shell, rows: &[Row], cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_2()
        .children(held::sort_choice(shell, rows, cx))
        .children(cards::resume_all(shell, rows, cx))
        .child(
            with_tooltip(
                button_with_icon(
                    "board-queue",
                    AppIcon::Play,
                    trn("ui.board.queue", rows.len()),
                    BtnKind::Primary,
                ),
                tr("ui.board.queue_tip"),
            )
            .on_click(cx.listener(|this, _, window, cx| decision_queue::start(this, window, cx))),
        )
}

fn empty(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    if shell.filter.is_on() {
        return task_filter::none(shell, cx).py(px(80.));
    }
    let only = task_filter::is_scoped(shell);
    let text = if only {
        tr("ui.board.empty.filtered")
    } else {
        tr("ui.board.empty.title")
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .py(px(80.))
        .child(empty_state_icon(AppIcon::NavBoard, text))
        .child(
            tall(button_with_icon(
                "board-first",
                AppIcon::Plus,
                tr("ui.header.new_task"),
                BtnKind::Primary,
            ))
            .on_click(cx.listener(|this, _, window, cx| new_task::open(this, window, cx))),
        )
        .children(only.then(|| task_filter::clear_button(cx)))
}

// ---------------------------------------------------------------- shared pieces

pub fn mono_label(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// A quiet word after its icon: a document, an agent.
fn noted(name: AppIcon, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon(name, ICON_SMALL))
        .child(div().min_w_0().truncate().child(text.into()))
}

/// The agents at work and the worktrees of a task, each with its icon.
pub fn counts(task: &BoardTask) -> Div {
    let part = |what: &str, name: AppIcon, n: usize, tip: SharedString| {
        with_tooltip(
            div()
                .id(format!("count-{what}-{}", task.id))
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(name, ICON_SMALL))
                .child(n.to_string()),
            tip,
        )
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(part(
            "agents",
            AppIcon::Agent,
            task.agents,
            trn("ui.board.agents", task.agents),
        ))
        .child(part(
            "worktrees",
            AppIcon::Branch,
            task.worktrees,
            trn("ui.board.worktrees", task.worktrees),
        ))
}

pub(super) fn divided<E: Styled>(row: E, line: bool) -> E {
    if line {
        row.border_t_1().border_color(c(theme::BORDER))
    } else {
        row
    }
}
