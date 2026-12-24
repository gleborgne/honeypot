//! The first tab of a task: its progress on top, then one to three columns: what was asked
//! (`home_request`), the conversation with a box to write, where it stands (`home_status`).

use gpui_kit::*;
use jiff::Timestamp;

use super::page_parts::{SIDE, column, older, segment_line};
use super::state::message_box;
use super::{home_request, home_status, talk};
use crate::app::{Route, Shell};
use crate::screens::decisions::alerts_card;
use crate::screens::{close_task, conversation, delete_task, lifecycle, prepare};
use honeypot_client::Decision;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Block, HomeLayout, home_layout};
use honeypot_view::viewmodel;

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
    let mut columns = div().flex().flex_1().min_h_0().w_full();
    match layout {
        HomeLayout::One => columns = columns.child(talk_column(shell, row, true, window, cx)),
        HomeLayout::Two { side } => {
            let scroll = shell.thread.page(&Tab::Home).side_scroll.clone();
            let talk = talk_column(shell, row, false, window, cx);
            let request = home_request::request(shell, row, window, cx);
            columns = columns.child(talk).child(
                side_column("home-side", side, &scroll)
                    .border_l_1()
                    .child(padded(home_status::status(shell, cx)))
                    .child(padded(request).border_t_1().border_color(c(theme::BORDER))),
            );
        }
        HomeLayout::Three { request, status } => {
            let page = shell.thread.page(&Tab::Home);
            let (left, right) = (page.request_scroll.clone(), page.side_scroll.clone());
            let asked = home_request::request(shell, row, window, cx);
            let talk = talk_column(shell, row, false, window, cx);
            columns = columns
                .child(
                    side_column("home-request", request, &left)
                        .border_r_1()
                        .child(padded(asked)),
                )
                .child(talk)
                .child(
                    side_column("home-side", status, &right)
                        .border_l_1()
                        .child(padded(home_status::status(shell, cx))),
                );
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

/// A column beside the conversation, with its own scroll.
fn side_column(id: &'static str, width: f32, scroll: &ScrollHandle) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .bg(c(theme::SURFACE_SOFT))
        .border_color(c(theme::BORDER))
}

fn padded(content: Div) -> Div {
    div()
        .flex_none()
        .w_full()
        .px(px(28.))
        .pt(px(16.))
        .pb(px(28.))
        .child(content)
}

/// The conversation: what waits for the human, what was said, the box to write. `alone`: the
/// request is folded on top of it.
fn talk_column(
    shell: &mut Shell,
    row: &Row,
    alone: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let blocks = if shell.thread.ready {
        model::blocks(&shell.thread.thread, &shell.thread.runs, Timestamp::now())
    } else {
        Vec::new()
    };
    // What waits for the human without a place in the thread: a stuck task.
    let elsewhere: Vec<Decision> = shell
        .store
        .inbox
        .iter()
        .filter(|d| d.task == row.task.id)
        .filter(|d| {
            !blocks.iter().any(|b| match b {
                Block::Ask { request, .. } => *request == d.id,
                Block::Proposal { proposal, .. } => *proposal == d.id,
                _ => false,
            })
        })
        .cloned()
        .collect();
    let elsewhere = viewmodel::decisions_by_card(&elsewhere);
    let (asks, said): (Vec<Block>, Vec<Block>) = blocks
        .into_iter()
        .partition(|b| matches!(b, Block::Ask { held: None, .. }));
    let scroll = shell.thread.page(&Tab::Home).scroll.clone();
    if shell.thread.ready {
        let reading = alone && shell.thread.page(&Tab::Home).show_request;
        place(
            shell,
            &scroll,
            said.len(),
            asks.len() + elsewhere.len(),
            reading,
        );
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
                .and_then(|exec| lifecycle::reason_panel(shell, &exec, cx)),
        );
    for ask in asks {
        column = column.child(talk::block_view(shell, row, ask, window, cx));
    }
    for group in &elsewhere {
        column = column.child(match group.as_slice() {
            [decision] => talk::decision_view(shell, decision, window, cx),
            alerts => alerts_card(alerts, cx).into_any_element(),
        });
    }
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
    if alone {
        column = column.children(home_status::live(shell, cx));
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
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

/// Where the page is: the questions first; without one, the last words. Then it follows the new
/// words, unless the human scrolled up to read. `reading`: the request is unfolded on top.
fn place(shell: &mut Shell, scroll: &ScrollHandle, blocks: usize, asks: usize, reading: bool) {
    let page = shell.thread.page_mut(&Tab::Home);
    let (before, asked) = std::mem::replace(&mut page.seen, (blocks, asks));
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if asks > asked && before > 0 {
        scroll.set_offset(point(px(0.), px(0.)));
    } else if (before == 0 && asks == 0 && !reading)
        || (blocks > before && before > 0 && left < 60.)
    {
        scroll.scroll_to_bottom();
    }
}

/// "≈ 55 %", the pieces, what they mean; at the right, what the human can do on the run.
fn progress(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let segments = model::task_segments(row);
    let bar = if segments.is_empty() {
        div()
            .w(px(200.))
            .child(progress_bar(row.done, theme::SUCCESS))
    } else {
        segment_line(&segments, 34., false)
    };
    div()
        .flex()
        .items_center()
        .gap(px(18.))
        .flex_none()
        .px(px(SIDE))
        .py(px(12.))
        .border_b_1()
        .border_color(c(theme::BORDER))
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
        )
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
        let why = match row.task.closed_at {
            Some(_) => "ui.thread.closed",
            None => "ui.thread.nobody",
        };
        return Some(foot.py_4().child(muted(tr(why))));
    }
    let to = message_box(shell, &Tab::Home, window, cx)?;
    let message = shell.thread.page(&Tab::Home).message.as_ref()?;
    Some(foot.pt_2().pb_5().child(conversation::write_box(
        message,
        "thread-message",
        &to,
        Default::default(),
        cx,
    )))
}
