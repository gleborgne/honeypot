//! The first tab of a task: its progress on top, then one to three columns: what was asked
//! (`home_request`), the conversation with a box to write, where it stands (`home_status`). What
//! waits for the human is above what scrolls.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use jiff::Timestamp;

use super::page_parts::{SIDE, column, older, segment_line};
use super::state::message_box;
use super::{home_request, home_status, talk};
use crate::app::{Route, Shell};
use crate::screens::account_choice;
use crate::screens::decisions::alerts_card;
use crate::screens::{
    close_task, cockpit, conversation, delete_task, lifecycle, machine_notice, prepare,
};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Block, HomeLayout, HomeTalk, home_layout, home_talk};
use honeypot_view::viewmodel;

/// Space on both sides of a column beside the conversation.
const COLUMN_SIDE: f32 = 28.;

/// The place of the request in the column at the right, when it is under "where it stands".
pub(super) const REQUEST_UNDER_STATUS: usize = 1;

/// `width`: the room of the page. It decides how many columns there are.
pub(super) fn render(
    shell: &mut Shell,
    row: &Row,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // Never started: the page to prepare it, with "Launch".
    if row.task.latest_execution.is_none() && row.task.closed_at.is_none() {
        return prepare::render(shell, &row.task, window, cx);
    }
    let layout = home_layout(width);
    let blocks = if shell.thread.ready {
        model::blocks(&shell.thread.thread, &shell.thread.runs, Timestamp::now())
    } else {
        Vec::new()
    };
    let talk = home_talk(blocks, &shell.store.inbox, &row.task.id);
    let cards = waiting_cards(shell, row, &talk, window, cx);
    let said = talk.said;
    let mut columns = div().flex().flex_1().min_h_0().w_full();
    match layout {
        HomeLayout::One => {
            let waiting = waiting(shell, cards, SIDE, 0.6)
                .map(|(zone, cards)| zone.child(cards.max_w(px(column() + 2. * SIDE))));
            let talk = talk_column(shell, row, said, true, window, cx);
            columns = columns.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(waiting)
                    .child(talk),
            );
        }
        HomeLayout::Two { side } => {
            let scroll = shell.thread.page(&Tab::Home).side_scroll.clone();
            let waiting =
                waiting(shell, cards, COLUMN_SIDE, 0.8).map(|(zone, cards)| zone.child(cards));
            let talk = talk_column(shell, row, said, false, window, cx);
            let request = home_request::request(shell, row, window, cx);
            let status = scrolled("home-side", &scroll)
                .child(padded(home_status::status(shell, row, cx)))
                .child(padded(request).border_t_1().border_color(c(theme::BORDER)));
            columns = columns.child(talk).child(
                side_column(side)
                    .border_l_1()
                    .children(waiting)
                    .child(status),
            );
        }
        HomeLayout::Three { request, status }
        | HomeLayout::Four {
            request, status, ..
        } => {
            let page = shell.thread.page(&Tab::Home);
            let (left, right) = (page.request_scroll.clone(), page.side_scroll.clone());
            let far = page.details_scroll.clone();
            let asked = home_request::request(shell, row, window, cx);
            let waiting =
                waiting(shell, cards, COLUMN_SIDE, 0.8).map(|(zone, cards)| zone.child(cards));
            let talk = talk_column(shell, row, said, false, window, cx);
            columns = columns
                .child(
                    side_column(request)
                        .border_r_1()
                        .child(scrolled("home-request", &left).child(padded(asked))),
                )
                .child(talk)
                .child(
                    side_column(status).border_l_1().children(waiting).child(
                        scrolled("home-side", &right)
                            .child(padded(home_status::status(shell, row, cx))),
                    ),
                );
            if let HomeLayout::Four { details, .. } = layout {
                columns = columns.children(cockpit::technical(shell, cx).map(|short| {
                    let title = home_status::column_title(tr("ui.thread.details"));
                    side_column(details).border_l_1().child(
                        scrolled("home-details", &far)
                            .child(padded(div().child(title.pb_2()).child(short))),
                    )
                }));
            }
        }
    }
    div()
        .flex()
        .flex_col()
        .size_full()
        .children(lifecycle::error_line(shell, cx))
        .child(progress(shell, row, cx))
        .child(columns)
        .into_any_element()
}

/// A column beside the conversation.
fn side_column(width: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .bg(c(theme::SURFACE_SOFT))
        .border_color(c(theme::BORDER))
}

/// The part of a column that scrolls.
fn scrolled(id: &'static str, scroll: &ScrollHandle) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(scroll)
}

/// What waits for the human, one card each.
fn waiting_cards(
    shell: &mut Shell,
    row: &Row,
    talk: &HomeTalk,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut cards = Vec::new();
    if let Some(out) = account_choice::of_task(shell, cx) {
        cards.push(out.into_any_element());
    }
    for ask in &talk.asks {
        cards.push(talk::block_view(shell, row, ask.clone(), window, cx));
    }
    for group in viewmodel::decisions_by_card(&talk.elsewhere) {
        cards.push(match group.as_slice() {
            [decision] => talk::decision_view(shell, decision, window, cx),
            alerts => alerts_card(alerts, cx).into_any_element(),
        });
    }
    cards
}

/// The place of the cards, above what scrolls, and the cards: the first thing the human sees.
/// Over `most` of the height they scroll on their own, and leave room for the rest.
fn waiting(
    shell: &Shell,
    cards: Vec<AnyElement>,
    side: f32,
    most: f32,
) -> Option<(Stateful<Div>, Div)> {
    if cards.is_empty() {
        return None;
    }
    let zone = div()
        .id("home-waiting")
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .max_h(relative(most))
        .overflow_y_scroll()
        .track_scroll(&shell.thread.page(&Tab::Home).waiting_scroll)
        .border_b_1()
        .border_color(c(theme::BORDER));
    let cards = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .mx_auto()
        .gap(px(12.))
        .px(px(side))
        .py(px(16.))
        .children(cards);
    Some((zone, cards))
}

fn padded(content: Div) -> Div {
    div()
        .flex_none()
        .w_full()
        .px(px(COLUMN_SIDE))
        .pt(px(16.))
        .pb(px(28.))
        .child(content)
}

/// The conversation: what was said, the box to write. `alone`: the request is folded on top of it.
fn talk_column(
    shell: &mut Shell,
    row: &Row,
    said: Vec<Block>,
    alone: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    // Its own page from the first draw: the place set below must not be lost with the blank one.
    let scroll = shell.thread.page_mut(&Tab::Home).scroll.clone();
    if shell.thread.ready {
        let reading = alone && shell.thread.page(&Tab::Home).show_request;
        place(shell, &scroll, said.len(), reading);
    }

    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .max_w(px(column() + 2. * SIDE))
        .mx_auto()
        .gap(px(20.))
        .px(px(SIDE))
        .py_5()
        .children(
            shell
                .cockpit
                .exec
                .clone()
                // Closed, the task cannot be resumed: nothing to explain.
                .filter(|_| row.task.closed_at.is_none())
                // Said above, with what can be done.
                .filter(|_| account_choice::of_task(shell, cx).is_none())
                .and_then(|exec| lifecycle::reason_panel(shell, &exec, cx)),
        );
    if alone {
        column = column.child(home_request::folded(shell, row, window, cx));
    }
    if !shell.thread.ready {
        column = column.child(muted(tr("ui.project.loading")));
    }
    let (skip, more) = older(shell, &Tab::Home, said.len(), cx);
    column = column.children(more);
    for block in said.into_iter().skip(skip) {
        column = column.child(talk::block_view(shell, row, block, window, cx));
    }
    column = column.children(machine_notice::nothing_since(shell));
    if alone {
        column = column.children(home_status::live(shell, row, cx));
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(
            div()
                .id("thread-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(column),
        )
        .children(foot(shell, row, window, cx))
}

/// Where the page is: the last words. Then it follows the new ones, unless the human scrolled up
/// to read. `reading`: the request is unfolded on top.
fn place(shell: &mut Shell, scroll: &ScrollHandle, blocks: usize, reading: bool) {
    let page = shell.thread.page_mut(&Tab::Home);
    let before = std::mem::replace(&mut page.seen, blocks);
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if (before == 0 && !reading) || (blocks > before && before > 0 && left < 60.) {
        scroll.scroll_to_bottom();
    }
}

/// Room for "step 3 of 7" and its pieces. With less, the buttons go on a line of their own.
const STANDS_MIN: f32 = 200.;

/// "≈ 55 %", the pieces, what they mean; at the right, what the human can do on the run.
fn progress(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let segments = model::task_segments(row);
    let bar = if segments.is_empty() {
        div()
            .w(px(200.))
            .child(progress_bar(row.done, theme::SUCCESS))
    } else {
        // The pieces get narrower before the buttons go under them.
        segment_line(&segments, 34., false)
            .flex_shrink_1()
            .min_w_0()
    };
    let stands = div()
        .flex()
        .flex_1()
        .min_w(px(STANDS_MIN))
        .items_center()
        .gap(px(18.))
        .child(
            div()
                .flex_none()
                .text_size(theme::text_title())
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.progress.clone()),
        )
        .children(row.task.progress.is_some().then_some(bar))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(model::task_summary(row)),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(18.))
        .gap_y_2()
        .flex_none()
        .px(px(SIDE))
        .py(px(12.))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(stands)
        .children(actions(shell, row, cx))
}

/// What the human can do on the run, then "the technical details".
fn actions(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let mut bar = div().flex().flex_none().items_center().gap_2();
    if row.task.closed_at.is_some() {
        let (project, task) = (close_task::project_of(&row.task), row.task.id.clone());
        return Some(
            bar.child(
                square_button(
                    "reopen-task",
                    AppIcon::Reopen,
                    vec![tr("ui.icons.reopen")],
                    SquareKind::Outline,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    close_task::reopen(this, project.clone(), task.clone(), window, cx);
                })),
            )
            .child(delete_task::delete_icon(&row.task.id, &row.task.title, cx)),
        );
    }
    let card = shell.store.task(&row.task.id)?;
    if let Some(exec) = &shell.cockpit.exec {
        bar = bar.child(lifecycle::action_bar(shell, card, exec, true, cx));
    }
    Some(
        bar.child(
            square_button(
                "open-details",
                AppIcon::PanelDetails,
                vec![tr("ui.thread.details")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Cockpit, window, cx))),
        ),
    )
}

/// Above the message box of a closed task: what writing does.
pub(super) fn closed_hint() -> Div {
    muted(tr("ui.thread.closed")).px(px(10.)).pb_2()
}

/// The message box, or why there is none.
fn foot(shell: &mut Shell, row: &Row, window: &mut Window, cx: &mut Context<Shell>) -> Option<Div> {
    if !shell.thread.ready {
        return None;
    }
    let foot = div()
        .flex_none()
        .w_full()
        .max_w(px(column() + 2. * SIDE))
        .mx_auto()
        .px(px(SIDE));
    if !shell.thread.thread.can_write() {
        return Some(foot.py_4().child(muted(tr("ui.thread.nobody"))));
    }
    let to = message_box(shell, &Tab::Home, window, cx)?;
    let message = shell.thread.page(&Tab::Home).message.as_ref()?;
    let folded = message.folded();
    let closed = row.task.closed_at.filter(|_| !folded);
    Some(
        foot.pt_2()
            .map(|foot| if folded { foot.pb_2() } else { foot.pb_5() })
            .children(closed.map(|_| closed_hint()))
            .child(conversation::write_box(
                message,
                "thread-message",
                &to,
                conversation::Extras {
                    held: machine_notice::open_is_silent(shell),
                    ..Default::default()
                },
                cx,
            )),
    )
}
