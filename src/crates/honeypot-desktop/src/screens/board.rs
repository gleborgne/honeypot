//! The Board ("Tableau"): every task at a glance, in groups that fold. What waits for the human
//! comes first, as cards that take the answer on the spot; then the work in progress, as cards
//! too, and the finished tasks as rows. The tasks kept for later stay out of the way, in a drawer
//! at the bottom.
//! The groups, sentences and numbers come from `honeypot_view::board`.

use std::collections::HashSet;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::prefs;
use crate::screens::task_filter::{self, is_open};
use crate::screens::task_tip::with_task_tip_under;
use crate::screens::{concierge, decision_queue, gauge, group_actions, new_task, row_actions};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::layout::{viewport_height, viewport_width};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row, Tone, linked_text};
use honeypot_view::board_top::page_gap;
use honeypot_view::dependents::{Sort, sort_by_held};
use honeypot_view::task_mark::has_progress;

mod cards;
mod fit;
mod groups;
mod held;
mod later;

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
    let side = if width < 1100. { 24. } else { 64. };
    let content = width - 2. * side;

    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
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
                .items_center()
                .gap_2()
                .child(task_filter::field(shell, &board, cx).w(px(300.)))
                .child(shell.project_filter(true, cx)),
        );
    // Under the title, and in the same child of the page: the ruler counts them.
    let head = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(head)
        .children(decision_queue::summary(shell, cx))
        .children(gauge::board_notice(shell, cx));

    let first = if is_open(shell, &board, Group::YourTurn) {
        let cards = board.rows(Group::YourTurn).len();
        cards.min(usize::from(cards::columns(content)))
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
            Group::DoneToday | Group::DoneEarlier | Group::Closed => {
                table(shell, rows, content, cx)
            }
            _ => cards::grid(shell, rows, content, &ruler, cx),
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
    let only = shell.only().is_some();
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

// ---------------------------------------------------------------- finished tasks

fn table(shell: &Shell, rows: &[Row], content: f32, cx: &mut Context<Shell>) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_section());
    for (ix, row) in rows.iter().enumerate() {
        let view = with_task_tip_under(row_view(row, content, cx), row, shell, cx);
        list = list.child(divided(view, ix > 0));
    }
    list
}

pub(super) fn divided<E: Styled>(row: E, line: bool) -> E {
    if line {
        row.border_t_1().border_color(c(theme::BORDER))
    } else {
        row
    }
}

fn row_view(row: &Row, content: f32, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let sentence = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .children(
            (row.tone == Tone::Alert)
                .then(|| icon_colored(AppIcon::Stuck, ICON_SMALL, theme::DANGER)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(c(match row.tone {
                    Tone::Plain => theme::TEXT_STRONG_MUTED,
                    Tone::Alert => theme::DANGER,
                }))
                .child(row.sentence.clone()),
        );
    focusable(
        div()
            .id(format!("row-{}", task.id))
            .flex()
            .items_center()
            .gap_4()
            .min_h(px(48.))
            .px(px(18.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .flex_none()
            .items_baseline()
            .gap(px(10.))
            .w(px((content * 0.29).max(220.)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(mono_label(linked_text(task)).flex_shrink_0()),
    )
    .child(sentence)
    .child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .w(px(200.))
            .child(
                progress_bar(row.done, theme::SUCCESS)
                    .w(px(84.))
                    .flex_none()
                    // Unknown: the room stays, the empty bar does not.
                    .when(!has_progress(row) && row.done == 0., |bar| bar.invisible()),
            )
            .child(muted(row.progress.clone()).whitespace_nowrap()),
    )
    .child(
        muted(row.when.clone())
            .flex()
            .flex_none()
            .justify_end()
            .w(px(72.))
            .whitespace_nowrap(),
    )
    .child(
        row_actions::icons(row, cx)
            .justify_end()
            .w(px(3. * ICON_BUTTON)),
    )
}
