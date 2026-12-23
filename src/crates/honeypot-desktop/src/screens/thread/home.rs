//! The first tab of a task: where it stands, what waits for the human, its description (folded),
//! the conversation, and a box to write.

use gpui_kit::*;
use jiff::Timestamp;

use super::page_parts::{SIDE, column, older, segment_line};
use super::state::message_box;
use super::{documents, open_tab, reload, talk};
use crate::app::{Route, Shell};
use crate::screens::{conversation, lifecycle, prepare};
use honeypot_client::Decision;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Block};

pub(super) fn render(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // Never started: the page to prepare it, with "Launch".
    if row.task.latest_execution.is_none() && row.task.closed_at.is_none() {
        return prepare::render(shell, &row.task, window, cx);
    }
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
    let (asks, said): (Vec<Block>, Vec<Block>) = blocks
        .into_iter()
        .partition(|b| matches!(b, Block::Ask { held: None, .. }));
    let scroll = shell.thread.page(&Tab::Home).scroll.clone();
    if shell.thread.ready {
        place(shell, &scroll, said.len(), asks.len() + elsewhere.len());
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
        .child(progress(shell, row, cx))
        .children(
            shell
                .cockpit
                .exec
                .clone()
                .and_then(|exec| lifecycle::reason_panel(shell, &exec, cx)),
        );
    for ask in asks {
        column = column.child(talk::block_view(shell, row, ask, window, cx));
    }
    for decision in &elsewhere {
        column = column.child(talk::decision_view(shell, decision, window, cx));
    }
    column = column.child(description_card(shell, row, window, cx));
    if !shell.thread.ready {
        column = column.child(muted(tr("ui.project.loading")));
    }
    let (skip, more) = older(shell, &Tab::Home, said.len(), cx);
    column = column.children(more);
    for block in said.into_iter().skip(skip) {
        column = column.child(talk::block_view(shell, row, block, window, cx));
    }
    div()
        .flex()
        .flex_col()
        .size_full()
        .children(lifecycle::error_line(shell, cx))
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
        .into_any_element()
}

/// Where the page is: the questions first; without one, the last words. Then it follows the new
/// words, unless the human scrolled up to read.
fn place(shell: &mut Shell, scroll: &ScrollHandle, blocks: usize, asks: usize) {
    let page = shell.thread.page_mut(&Tab::Home);
    let (before, asked) = std::mem::replace(&mut page.seen, (blocks, asks));
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if asks > asked && before > 0 {
        scroll.set_offset(point(px(0.), px(0.)));
    } else if (before == 0 && asks == 0 && !page.show_description)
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
        .min_h(px(TALL))
        .child(
            div()
                .flex_none()
                .text_size(px(19.))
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
        let (project, task) = (
            row.task
                .project()
                .cloned()
                .unwrap_or_else(|| honeypot_client::api::NO_PROJECT.into()),
            row.task.id.clone(),
        );
        return Some(
            bar.child(
                button_with_icon(
                    "reopen-task",
                    AppIcon::Reopen,
                    tr("ui.icons.reopen"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    crate::screens::close_task::reopen(
                        this,
                        project.clone(),
                        task.clone(),
                        window,
                        cx,
                    );
                })),
            ),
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

/// The description: its first words and the documents; unfolded, everything the task is about.
fn description_card(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let open = shell.thread.page(&Tab::Home).show_description;
    let first = row
        .task
        .description
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned();
    let head = focusable(
        div()
            .id("description-fold")
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(TALL))
            .px_4()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.thread.description"))
            .aria_expanded(open)
            .on_click(cx.listener(|this, _, _, cx| {
                let page = this.thread.page_mut(&Tab::Home);
                page.show_description = !page.show_description;
                reload(this);
                cx.notify();
            })),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    ))
    .child(
        div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("ui.thread.description")),
    )
    .children((!open && !first.is_empty()).then(|| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(first)
    }));
    let card = card()
        .rounded(theme::radius_section())
        .py(px(6.))
        .child(head);
    if open {
        let details = documents::description(shell, row, window, cx);
        return card.child(div().px_4().pt_2().pb_3().child(details));
    }
    if shell.thread.documents.is_empty() {
        return card;
    }
    let mut chips = div().flex().flex_wrap().gap_2().px(px(14.)).pt_1().pb_2();
    for document in &shell.thread.documents {
        let tab = Tab::Document(document.name.clone());
        chips = chips.child(
            focusable(
                div()
                    .id(SharedString::from(format!("chip-{}", document.name)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .max_w_full()
                    .h(px(36.))
                    .px_3()
                    .rounded(theme::radius_small())
                    .border_1()
                    .border_color(c(theme::BORDER_STRONG))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(document.title.clone())
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .on_click(cx.listener(move |this, _, _, cx| open_tab(this, tab.clone(), cx))),
            )
            .child(icon(AppIcon::FileRead, ICON_SMALL))
            .child(div().min_w_0().truncate().child(document.title.clone())),
        );
    }
    card.child(chips)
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
