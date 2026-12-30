//! "Your turn": the cards of the tasks where nothing goes on without the human. They take the
//! answer on the spot. The queue goes through them one by one.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::actions::Look;
use super::card_head::{asked_title, frame, place, sentence};
use super::preview::previewed;
use super::{Drawn, actions, counts, first, held, measure, meta};
use crate::app::Shell;
use crate::screens::cut_notice::writing_main;
use crate::screens::decision_queue;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{self, Row};
use honeypot_view::board_layout::asked_grid;

/// The space left around a card the Board scrolls to.
const REVEAL_MARGIN: Pixels = px(12.);

/// The square that says what a card asks.
const SQUARE: f32 = 36.;

/// At the right of the title of the group: the order, "Take them all up again", and the queue.
pub(super) fn tools(drawn: &Drawn, rows: &[Row], cx: &mut Context<Shell>) -> Div {
    let shell = drawn.shell;
    let queue = tall(button_with_icon(
        "board-queue",
        AppIcon::Play,
        trn("ui.board.queue", rows.len()),
        BtnKind::Secondary,
    ))
    .rounded(theme::radius());
    let queue = with_queue_tip(queue, drawn.cut.is_some(), cx);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(actions::resume_all(shell, rows, cx))
        .children(held::sort_choice(drawn, rows, cx))
        .child(queue)
}

fn with_queue_tip(queue: Stateful<Div>, cut: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let queue = if cut {
        queue
    } else {
        with_tooltip(queue, tr("ui.board.queue_tip"))
    };
    writing_main(queue, cut, cx, decision_queue::start)
}

pub(super) fn grid(drawn: &Drawn, rows: &[Row], cx: &mut Context<Shell>) -> Div {
    let (columns, height) = asked_grid(drawn.page, rows.len());
    let cards = rows.iter().enumerate().map(|(ix, row)| {
        let silent = drawn.shell.store.silent_place(&row.task.id).is_some();
        // Nobody can answer a machine that is silent: nothing to call the human for.
        let card = match ix == 0 && !silent {
            true => first::card(drawn, row, cx),
            false => card(drawn, row, cx),
        };
        let card = previewed(card, drawn, row, cx);
        if ix == 0 { card.row_span(height) } else { card }
    });
    div()
        .grid()
        .grid_cols(columns)
        .gap(px(14.))
        .children(cards.collect::<Vec<_>>())
}

fn card(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let shell = drawn.shell;
    let task = &row.task;
    let say = board::sentence(row, &drawn.scene);
    let measure = board::measure(row);
    let faded = drawn.cut_for(&task.id).is_some();
    let buttons = actions::of(shell, row, Look::LIGHT, cx);
    let silent = shell.store.silent_place(&task.id).is_some();
    // After a pass through the requests, the keyboard comes back to its card.
    let back = shell.queue.back_on.as_ref() == Some(&task.id);
    // It takes the room left: the buttons of a row of cards are at the same height.
    let words = sentence(&say).flex_grow(1.).items_start().content_start();
    let others = Some(row.others_to_decide()).filter(|n| *n > 0 && row.decision.is_some());
    let buttons = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(buttons.answers)
        .children(others.map(|others| meta(trn("ui.board.more", others))))
        .child(div().flex_1())
        .children(buttons.open);
    let last = div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(18.))
        .children(place(shell, row, cx))
        .children(measure.as_ref().map(|m| measure::bar(m, faded)))
        .children(measure.as_ref().map(measure::words))
        .children(measure.is_none().then(|| div().flex_1()))
        .children(task.status.is_some().then(|| counts(task)));
    let square = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(SQUARE))
        .rounded(theme::radius())
        .map(|square| match silent || faded {
            true => square
                .bg(c(theme::SURFACE_MUTED))
                .text_color(c(theme::TEXT_STRONG_MUTED)),
            false => square.bg(c(theme::HONEY)).text_color(c(theme::ON_ACCENT)),
        })
        .child(icon(board::kind_icon(row), 18.));
    let beside = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(8.))
        .child(asked_title(drawn, row))
        .child(words)
        .children(board::synthesis::warning(row).map(|s| meta(s).text_color(c(theme::DANGER))))
        .children(board::synthesis::parallel(row).map(meta))
        .child(buttons)
        .children(held::line(shell, &task.id, false, cx));
    frame(drawn, row)
        .gap(px(10.))
        .px_4()
        .py(px(14.))
        .when(!silent, |card| {
            card.hover(|s| s.border_color(c(theme::BORDER_STRONG)))
        })
        .when(back, |card| {
            card.child(reveal(&shell.queue.back_hidden, &shell.board.scroll))
        })
        .child(
            div()
                .flex()
                .flex_grow(1.)
                .gap_3()
                .child(square)
                .child(beside),
        )
        .child(last)
}

/// Scrolls the Board, once for each time `hidden` is set, just enough to show the card it is laid
/// over.
pub(super) fn reveal(hidden: &Rc<Cell<bool>>, scroll: &ScrollHandle) -> impl IntoElement + use<> {
    let (hidden, scroll) = (hidden.clone(), scroll.clone());
    canvas(
        move |bounds, window, _| {
            if !hidden.replace(false) {
                return;
            }
            let (view, mut offset) = (scroll.bounds(), scroll.offset());
            if bounds.top() < view.top() {
                offset.y += view.top() - bounds.top() + REVEAL_MARGIN;
            } else if bounds.bottom() > view.bottom() {
                offset.y -= bounds.bottom() - view.bottom() + REVEAL_MARGIN;
            } else {
                return;
            }
            window.on_next_frame(move |window, _| {
                scroll.set_offset(offset);
                window.refresh();
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}
