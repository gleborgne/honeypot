//! The team in the page of its task: the offer, or the agents at work, take the place of the
//! conversation; once the team is over, it has a tab of its own. What it says comes from
//! `honeypot_view::team`.

use gpui_kit::*;
use honeypot_core::RequestId;
use honeypot_core::team_view::TeamView;

use super::head_bar::head_bar;
use super::home_state;
use super::page_parts::PAGE_SIDE;
use super::{team_cards, team_compare, team_offer, team_state, team_timeline, waits};
use crate::app::{CloseDialog, Shell};
use crate::screens::lifecycle;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, Color, c};
use honeypot_view::board::Row;
use honeypot_view::team::{self as model, TeamHead};
use honeypot_view::thread::{Block, Wait, WaitingCard, Waits, has_room_for_lines};

/// Between two cards.
const GAP: f32 = 18.;

/// What the team makes of the first page of its task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fills {
    /// The plan is ready, and can be shared out.
    Offer,
    /// The agents, from the start to the end of the team.
    Team,
}

/// `None`: the usual page of a task.
pub(super) fn fills(shell: &Shell, row: &Row) -> Option<Fills> {
    let team = shell.thread.team();
    if row.task.closed_at.is_some() {
        return None;
    }
    if team.view.as_ref().is_some_and(model::fills_the_page) {
        return Some(Fills::Team);
    }
    let offered = team.proposal.is_some() && model::offered(&row.task).is_some();
    offered.then_some(Fills::Offer)
}

/// What the bar under the tabs says of the team. `None`: what it says of any task.
pub(super) fn head(shell: &Shell, row: &Row) -> Option<TeamHead> {
    match fills(shell, row)? {
        Fills::Offer => Some(model::offer_head()),
        Fills::Team => model::team_head(shell.thread.team().view.as_ref()?),
    }
}

/// The first page of a task with a team.
pub(super) fn home(
    shell: &mut Shell,
    row: &Row,
    fills: Fills,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let page = match fills {
        Fills::Offer => offer(shell, row, width, window, cx),
        Fills::Team => {
            let cards = match team_compare::view(shell, width, window, cx) {
                Some(compared) => vec![compared],
                None => {
                    let mut cards = other_waits(shell, row, fills, width, window, cx);
                    cards.extend(team(shell, width, cx));
                    cards
                }
            };
            scrolled(shell, cards, cx).into_any_element()
        }
    };
    let head = head_bar(shell, row, cx);
    div()
        .flex()
        .flex_col()
        .size_full()
        .children(lifecycle::error_line(shell, cx))
        .child(head)
        .child(page)
        .into_any_element()
}

/// The offer has the page, under what else waits. The page does not scroll: the buttons of the
/// offer stay in sight.
fn offer(
    shell: &mut Shell,
    row: &Row,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let above = other_waits(shell, row, Fills::Offer, width, window, cx);
    let page = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(GAP))
        .p(px(PAGE_SIDE))
        .bg(c(theme::BG));
    let Some(card) = team_offer::card(shell, true, window, cx) else {
        return page.children(above).into_any_element();
    };
    let scroll = &shell.thread.team().scroll;
    let cards = team_offer::under(above, card, scroll, GAP);
    page.children(cards).into_any_element()
}

/// The tab of a team that is over: what it did, to read.
pub(super) fn tab(
    shell: &mut Shell,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let cards = match team_compare::view(shell, width, window, cx) {
        Some(compared) => vec![compared],
        None => team(shell, width, cx),
    };
    scrolled(shell, cards, cx).into_any_element()
}

fn scrolled(shell: &Shell, cards: Vec<AnyElement>, cx: &mut Context<Shell>) -> Stateful<Div> {
    let team = shell.thread.team();
    let page = div()
        .id("team-page")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(GAP))
        .p(px(PAGE_SIDE))
        .bg(c(theme::BG))
        .overflow_y_scroll()
        .track_scroll(&team.scroll)
        .children(cards);
    match &team.compare {
        Some(compare) => page
            .role(Role::Group)
            .aria_label(compare.name())
            .track_focus(&compare.focus)
            .on_action(cx.listener(|this, _: &CloseDialog, window, cx| {
                team_state::close_compare(this, window, cx)
            })),
        None => page,
    }
}

/// What waits for the human first, then the timeline, then what the agents left.
fn team(shell: &mut Shell, width: f32, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let Some(view) = shell.thread.team().view.clone() else {
        return vec![home_state::busy_line("team-reading", tr("ui.loading")).into_any_element()];
    };
    let page = model::team_page(&view);
    let mut cards = Vec::new();
    for down in &page.down {
        cards.push(team_cards::down(shell, &view.execution, down, cx).into_any_element());
    }
    if let Some(versions) = &page.versions {
        cards.push(team_cards::versions(shell, versions, cx).into_any_element());
    }
    let width = width - 2. * PAGE_SIDE;
    let timeline = team_timeline::card(&view.execution, &page.timeline, width, cx);
    cards.push(timeline.into_any_element());
    cards.extend(team_cards::left(shell, &page, width, cx));
    cards
}

/// What else waits for the human in this task: a permission, a question. What the team says itself
/// is left out.
fn other_waits(
    shell: &mut Shell,
    row: &Row,
    fills: Fills,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut waits = home_state::told(shell, row).waits;
    let said = match fills {
        Fills::Offer => plan_reviews(shell, row),
        Fills::Team => said_by_team(shell.thread.team().view.as_ref()),
    };
    waits.list.retain(|wait| !is_said(wait, &said));
    // Their count is for all of them: each card says what it asks.
    let waits = Waits {
        title: None,
        note: None,
        ..waits
    };
    waits::cards(shell, row, waits, has_room_for_lines(width), window, cx)
}

/// "Approve the plan": the offer is the answer to it.
fn plan_reviews(shell: &Shell, row: &Row) -> Vec<RequestId> {
    let Some(offer) = &shell.thread.team().proposal else {
        return Vec::new();
    };
    let asked = shell.store.inbox.iter().filter(|d| d.task == row.task.id);
    asked
        .filter(|d| model::is_plan_gate(offer, &d.id))
        .map(|d| d.id.clone())
        .collect()
}

/// The requests the cards of the team show.
fn said_by_team(view: Option<&TeamView>) -> Vec<RequestId> {
    let Some(view) = view else {
        return Vec::new();
    };
    let down = model::down_cards(view).into_iter();
    let versions = view.versions.iter().filter(|v| v.open);
    down.filter_map(|card| card.request)
        .chain(versions.map(|v| v.request.clone()))
        .collect()
}

fn is_said(wait: &Wait, said: &[RequestId]) -> bool {
    match wait {
        Wait::Card(WaitingCard::Ask {
            block: Block::Ask { request, .. },
            ..
        }) => said.contains(request),
        Wait::Card(WaitingCard::Request { decision, .. }) => said.contains(&decision.id),
        _ => false,
    }
}

// ---------------------------------------------------------------- pieces of the cards

/// A white card. `amber`: nothing goes on without the human.
pub(super) fn frame(amber: bool) -> Div {
    let edge: Color = if amber { theme::ACCENT } else { theme::BORDER };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w_0()
        .px(px(20.))
        .py(px(18.))
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(edge))
        .rounded(theme::radius_section())
}

/// The title of a card, and when it happened, at the right.
pub(super) fn titled(title: impl Into<SharedString>, when: Option<String>) -> Div {
    let title = div()
        .flex_1()
        .min_w_0()
        .text_size(theme::text_heading())
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into());
    div()
        .flex()
        .items_start()
        .gap_4()
        .child(title)
        .children(when.map(|when| small(when).flex_none().mt(px(3.))))
}

/// Small words under the others.
pub(super) fn small(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// The buttons of a card.
pub(super) fn buttons() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}
