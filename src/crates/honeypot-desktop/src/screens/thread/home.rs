//! The first tab of a task: its progress on top, then one to four columns: what was asked
//! (`home_request`), the conversation with the cards of the logbook and a box to write, where it
//! stands (`home_status`). In one column, where it stands is a band (`standing_band`). What waits
//! for the human is above what scrolls. While its review is on screen (`review_page`), the report
//! and the review take the place of the columns.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::home_state::{self, Told};
use super::home_status::{self, Place};
use super::page_parts::{PAGE_SIDE, SIDE, column, skipped};
use super::points_places::message_place;
use super::state::message_box;
use super::{
    document_state, home_request, logbook, logbook_map, report_card, review_page, standing_band,
    talk, team_offer, team_page, waiting, waits,
};
use crate::app::Shell;
use crate::screens::account_choice;
use crate::screens::conversation::WriteTo;
use crate::screens::{
    agent_review, cockpit, conversation, cut_notice, lifecycle, machine_notice, points, prepare,
};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, is_held_by_you};
use honeypot_view::tabs::Tab;
use honeypot_view::team;
use honeypot_view::thread::{
    HomeLayout, Line, has_room_for_lines, request_standing::request_layout,
};

/// Space on both sides of a column beside the conversation.
const COLUMN_SIDE: f32 = 20.;
/// Between the cards above what scrolls, then over and under them.
const WAITING_GAP: f32 = 10.;
const WAITING_TOP: f32 = 14.;
/// The part of the height they may take: enough for a request with its buttons.
const MOST_OF_PAGE: f32 = 0.72;
const MOST_OF_COLUMN: f32 = 0.75;
/// In a window lower than this, the buttons of a request come before where the task stands.
const LOW_WINDOW: f32 = 780.;
const MOST_OF_LOW_PAGE: f32 = 0.8;
/// The part of the height the offer of a team takes on top of theirs.
const OFFER_MORE: f32 = 0.12;

/// `width`: the room of the page. It decides how many columns there are.
pub(super) fn render(
    shell: &mut Shell,
    row: &Row,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // Never started: the page to prepare it, with "Launch".
    if row.task.latest_execution.is_none() {
        return prepare::render(shell, &row.task, window, cx);
    }
    if let Some(fills) = team_page::fills(shell, row) {
        return team_page::home(shell, row, fills, width, window, cx);
    }
    if shell.thread.summary_compact && agent_review::pane(shell, &row.task).is_none() {
        return page(shell, cx)
            .child(summary(shell, row, width, window, cx))
            .into_any_element();
    }
    let mut told = home_state::told(shell, row);
    if shell.thread.summary_docked {
        if let Some(pane) = agent_review::pane(shell, &row.task)
            .filter(|_| !agent_review::shows_talk(shell, &row.task.id))
        {
            return page(shell, cx)
                .child(review_page::page(shell, &row.task, &told, &pane, width, cx))
                .into_any_element();
        }
        let talk = talk_column(shell, row, &mut told, window, cx);
        let mut body = div().flex().flex_1().min_h_0().child(talk);
        if let HomeLayout::Four { details, .. } = request_layout(width, told.request.is_some())
            && let Some(short) = cockpit::technical(shell, cx)
        {
            let scroll = &shell.thread.page(&Tab::Home).details_scroll;
            let title = home_status::column_title(tr("ui.thread.details"));
            body = body.child(
                side_column(details).border_l_1().child(
                    scrolled("home-details", scroll)
                        .child(padded(div().child(title.pb_2()).child(short)).pt(px(20.))),
                ),
            );
        }
        return page(shell, cx).child(body).into_any_element();
    }
    let layout = request_layout(width, told.request.is_some());
    let mut waits = std::mem::take(&mut told.waits);
    let pane = agent_review::pane(shell, &row.task)
        .filter(|_| !agent_review::shows_talk(shell, &row.task.id));
    if pane.is_some() {
        waits = waits.beside_the_review(&shell.store.inbox);
    }
    let on_lines = layout == HomeLayout::One && has_room_for_lines(width);
    let cards = waits::cards(shell, row, waits, on_lines, window, cx);
    // After what waits for the human: nothing is held by it.
    let plan = shell.thread.team().proposal.as_ref();
    let offer = team::is_offered_beside(&row.task, plan)
        .then(|| team_offer::card(shell, false, window, cx))
        .flatten();
    let cards = Above { cards, offer };
    if let Some(pane) = pane {
        // Its own page from the first draw, for the place it is scrolled to.
        shell.thread.page_mut(&Tab::Home);
        return page(shell, cx)
            .children(waiting(shell, cards, PAGE_SIDE, MOST_OF_PAGE))
            .child(review_page::page(shell, &row.task, &told, &pane, width, cx))
            .into_any_element();
    }
    let mut columns = div().flex().flex_1().min_h_0().w_full();
    match layout {
        HomeLayout::One => {
            let low = window.viewport_size().height < px(LOW_WINDOW);
            let asked_first = low && !cards.cards.is_empty() && cards.offer.is_none();
            let request = told
                .request
                .as_ref()
                .map(|request| padded(super::request_card::card(shell, request, false, cx)).py_2());
            let band = (!asked_first || request.is_some())
                .then(|| standing_band::band(shell, row, &told, window, cx));
            let most = match asked_first {
                true => MOST_OF_LOW_PAGE,
                false => MOST_OF_PAGE,
            };
            let waiting = waiting(shell, cards, PAGE_SIDE, most);
            let talk = talk_column(shell, row, &mut told, window, cx);
            columns = columns.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(waiting)
                    .children(report_card::line(shell, cx))
                    .children(request)
                    .children(band)
                    .child(talk),
            );
        }
        HomeLayout::Two { side } => {
            let scroll = shell.thread.page(&Tab::Home).side_scroll.clone();
            let waiting = waiting(shell, cards, COLUMN_SIDE, MOST_OF_COLUMN);
            let status = status(shell, row, &told, &scroll, cx);
            let talk = talk_column(shell, row, &mut told, window, cx);
            let request = home_request::request(shell, row, window, cx);
            let status = status.child(
                padded(request)
                    .mt(px(22.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(c(theme::BORDER)),
            );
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
            let held = is_held_by_you(row);
            let place = if held { PAGE_SIDE } else { COLUMN_SIDE };
            let waiting = waiting(shell, cards, place, MOST_OF_COLUMN);
            let (over_talk, beside) = if held {
                (waiting, None)
            } else {
                (None, waiting)
            };
            let side = self::status(shell, row, &told, &right, cx);
            let talk = talk_column(shell, row, &mut told, window, cx);
            columns = columns
                .child(
                    side_column(request)
                        .border_r_1()
                        .child(scrolled("home-request", &left).child(padded(asked).pt(px(20.)))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .children(over_talk)
                        .child(talk),
                )
                .child(
                    side_column(status)
                        .border_l_1()
                        .children(beside)
                        .child(side),
                );
            if let HomeLayout::Four { details, .. } = layout {
                columns = columns.children(cockpit::technical(shell, cx).map(|short| {
                    let title = home_status::column_title(tr("ui.thread.details"));
                    side_column(details).border_l_1().child(
                        scrolled("home-details", &far)
                            .child(padded(div().child(title.pb_2()).child(short)).pt(px(20.))),
                    )
                }));
            }
        }
    }
    page(shell, cx).child(columns).into_any_element()
}

pub(super) fn summary(
    shell: &mut Shell,
    row: &Row,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let scroll = shell.thread.page_mut(&Tab::Home).summary_scroll.clone();
    let waits = home_state::summary_waits(shell, row);
    let waits = if agent_review::pane(shell, &row.task).is_some()
        && !agent_review::shows_talk(shell, &row.task.id)
        && shell.thread.tabs().visible().any(|tab| *tab == Tab::Home)
    {
        waits.beside_the_review(&shell.store.inbox)
    } else {
        waits
    };
    let mut waits = waits;
    let reading = honeypot_view::board::synthesis::reading(&row.task, row.decision.as_ref())
        .filter(|_| row.more == 0 && !row.landed)
        .and_then(|doc| Some((doc, waits.after_reading(&row.decision.as_ref()?.id)?)));
    let cards = waits::cards(shell, row, waits, false, window, cx);
    let offer = team::is_offered_beside(&row.task, shell.thread.team().proposal.as_ref())
        .then(|| team_offer::card(shell, false, window, cx))
        .flatten();
    let has_cards = !cards.is_empty();
    // Keep a single scroll surface even when the request and decisions are long.
    let above = if offer.is_some() {
        waiting(shell, Above { cards, offer }, COLUMN_SIDE, 0.45)
    } else if has_cards {
        Some(
            waiting_cards(cards, COLUMN_SIDE)
                .border_b_1()
                .border_color(c(theme::BORDER))
                .into_any_element(),
        )
    } else {
        None
    };
    shell.thread.summary_visible = true;
    let changes = shell.observe_summary(row, window);
    let body = super::live_summary::body(shell, row, changes, has_cards, reading.is_some(), cx);
    let request = super::live_summary::request(shell, row, window, cx);
    let content = scrolled("task-synthesis", &scroll);
    let content = if let Some((doc, decision)) = reading {
        content
            .child(super::live_summary::reading(shell, row, doc, &decision, cx))
            .children(above)
            .child(
                super::live_summary::align(super::ask_card::review_buttons(shell, &decision, cx))
                    .py_2(),
            )
            .child(request)
            .child(body)
    } else {
        content.child(request).children(above).child(body)
    };
    side_column(width)
        .border_r_1()
        .child(super::live_summary::header(shell, cx))
        .child(content)
        .children(
            (shell.thread.ready && shell.thread.thread.can_write())
                .then(|| super::live_summary::align(write_line(shell)).pt_2()),
        )
        .children(foot(shell, row, window, cx).map(super::live_summary::align))
}

/// The messages to the task that are on their way.
fn going(shell: &Shell) -> Vec<conversation::Going> {
    let task = shell.thread.task.clone();
    let to = task.map(|task| WriteTo::Task(task, Tab::Home));
    to.map(|to| conversation::going(shell, &to))
        .unwrap_or_default()
}

/// Over the box under the summary: what it is for, or the message that leaves, since the
/// conversation is on another page.
fn write_line(shell: &Shell) -> Div {
    match going(shell).pop() {
        None => muted(tr("ui.thread.write_task")),
        Some(message) => div()
            .flex()
            .gap_2()
            .child(muted(tr("ui.thread.you_sending")).flex_none())
            .child(div().min_w_0().truncate().child(message.title())),
    }
}

/// What is above the columns, whatever they are.
fn page(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .children(lifecycle::error_line(shell, cx))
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

/// Where the task stands, part by part. Each one keeps its place, for what brings it on screen.
fn status(
    shell: &Shell,
    row: &Row,
    told: &Told,
    scroll: &ScrollHandle,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let parts = home_status::parts(shell, row, told, cx);
    let first = Place::Standing as usize;
    let parts = (parts.into_iter().enumerate()).map(|(n, part)| match part {
        Some(part) => padded(part).pt(px(if n == first { 20. } else { 22. })),
        None => div().flex_none(),
    });
    scrolled("home-side", scroll).pb(px(20.)).children(parts)
}

/// What is above what scrolls.
struct Above {
    /// What waits for the human.
    cards: Vec<AnyElement>,
    /// The team offered for the plan of an idle task: nothing is held by it.
    offer: Option<Div>,
}

fn waiting_cards(cards: Vec<AnyElement>, side: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .gap(px(WAITING_GAP))
        .px(px(side))
        .py(px(WAITING_TOP))
        .children(cards)
}

/// The place of the cards, above what scrolls: the first thing the human sees. Over `most` of the
/// height they scroll on their own, and leave room for the rest. An offer takes a little more, and
/// keeps its title and its buttons in sight.
fn waiting(shell: &Shell, above: Above, side: f32, most: f32) -> Option<AnyElement> {
    let Above { cards, offer } = above;
    let scroll = &shell.thread.page(&Tab::Home).waiting_scroll;
    if let Some(offer) = offer {
        let least = team_offer::least(!cards.is_empty()) + 2. * WAITING_TOP;
        let place = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .min_h(px(least))
            .max_h(relative(most + OFFER_MORE))
            .gap(px(WAITING_GAP))
            .px(px(side))
            .py(px(WAITING_TOP))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .children(team_offer::under(cards, offer, scroll, WAITING_GAP));
        return Some(place.into_any_element());
    }
    if cards.is_empty() {
        return None;
    }
    let cards = waiting_cards(cards, side);
    Some(
        div()
            .id("home-waiting")
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_h(relative(most))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(cards)
            .into_any_element(),
    )
}

fn padded(content: Div) -> Div {
    div()
        .flex_none()
        .w_full()
        .px(px(COLUMN_SIDE))
        .child(content)
}

/// The conversation: what was said, a card where each batch of work ended, the box to write.
fn talk_column(
    shell: &mut Shell,
    row: &Row,
    told: &mut Told,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let lines = std::mem::take(&mut told.lines);
    // Its own page from the first draw: the place set below must not be lost with the blank one.
    let scroll = shell.thread.page_mut(&Tab::Home).scroll.clone();
    if shell.thread.ready {
        place(shell, &scroll, lines.len());
        document_state::go(shell, &Tab::Home, window, cx);
    }

    let align = |content: Div| {
        content
            .max_w(px(column() + 2. * SIDE))
            .mx_auto()
            .px(px(SIDE))
    };
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .map(align)
        .gap(px(18.))
        .py_5()
        .children(
            shell
                .cockpit
                .exec
                .clone()
                // Said above, with what can be done.
                .filter(|_| account_choice::of_task(shell, cx).is_none())
                .and_then(|exec| lifecycle::reason_panel(shell, &exec, cx)),
        );
    if !shell.thread.ready {
        column = column.children(waiting::loading(shell));
    }
    let only = shell.thread.home().only;
    let skip = skipped(shell, &Tab::Home, lines.len(), window, cx);
    for line in lines.into_iter().skip(skip) {
        column = column.child(match line {
            Line::Block(block) => {
                let id = block.id().to_owned();
                let spot = document_state::marked(shell, &Tab::Home, message_place(&id));
                let block = talk::block_view(shell, row, block, window, cx).into_any_element();
                points::message(&id, block, cx)
                    .relative()
                    .child(spot)
                    .into_any_element()
            }
            Line::Batch(at) => logbook::card(shell, &told.logbook, at, cx),
        });
    }
    for message in going(shell) {
        column = column.child(talk::going(&message, cx));
    }
    column = column
        .children(machine_notice::nothing_since(shell))
        .children(told.logbook.current.as_ref().map(logbook::current))
        // Said in the last card, when there is one.
        .children(
            (told.logbook.cards.is_empty() && told.logbook.current.is_some())
                .then(|| logbook::no_text(shell, &told.logbook, cx))
                .flatten(),
        )
        .children(only.then(|| logbook::whole_talk(cx)));
    // A short conversation stands at the bottom, over the box to write.
    let column = div()
        .flex()
        .flex_col()
        .flex_none()
        .justify_end()
        .w_full()
        .min_h_full()
        .child(column);
    let map = logbook_map::map(shell, &told.logbook, scroll.bounds().size, cx);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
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
                .children(map),
        )
        .children(
            (!shell.thread.summary_docked)
                .then(|| foot(shell, row, window, cx))
                .flatten()
                .map(align),
        )
}

/// Where the page is: the last words. Then it follows the new ones, unless the human scrolled up
/// to read.
fn place(shell: &mut Shell, scroll: &ScrollHandle, blocks: usize) {
    let page = shell.thread.page_mut(&Tab::Home);
    let before = std::mem::replace(&mut page.seen, blocks);
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if before == 0 || (blocks > before && before > 0 && left < 60.) {
        scroll.scroll_to_bottom();
    }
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
    let foot = div().flex_none().w_full();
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
                    kept: cut_notice::kept(shell),
                    ..Default::default()
                },
                cx,
            )),
    )
}
