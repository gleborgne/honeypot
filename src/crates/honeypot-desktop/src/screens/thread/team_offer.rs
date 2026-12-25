//! "Start 3 agents?": the parts of the plan that can move at the same time, the model of each, and
//! the two ways to go on. The title and the buttons are always in sight: only the parts scroll.

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::*;

use super::reload;
use super::team_page::{buttons, frame, small, titled};
use super::team_state::{self, Key};
use crate::app::Shell;
use crate::harness_models;
use crate::screens::pickers::{self, Menu, below, menu_box, menu_row, menu_title};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::team::{self as model, OfferPart};

/// The room of the scroll bar, taken from the margin of the card.
const BAR: f32 = 16.;
/// Height of the button that says the model.
const PICKER: f32 = 30.;

/// The least height of the card: its title, its buttons and the first part.
const LEAST: f32 = 290.;
/// The same with nothing above it: there is room for the start of a second part.
const LEAST_ALONE: f32 = 330.;
/// The least height of the cards above it, when there are some.
const LEAST_ABOVE: f32 = 70.;

/// The offer under what waits for the human. It takes its height from the column it is in, and
/// each of the two scrolls on its own. `above`: the cards that wait, `scroll`: their place.
pub(super) fn under(
    above: Vec<AnyElement>,
    offer: Div,
    scroll: &ScrollHandle,
    gap: f32,
) -> impl IntoIterator<Item = AnyElement> {
    let above = (!above.is_empty()).then(|| {
        let cards = above.into_iter();
        div()
            .id("offer-above")
            .flex()
            .flex_col()
            .flex_initial()
            .min_h(px(LEAST_ABOVE))
            .gap(px(gap))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .children(cards.map(|card| div().flex_none().w_full().child(card)))
            .into_any_element()
    });
    above.into_iter().chain([offer.into_any_element()])
}

/// The least height of a place that holds the offer, with cards above it or not.
pub(super) fn least(above: bool) -> f32 {
    match above {
        true => LEAST + LEAST_ABOVE,
        false => LEAST_ALONE,
    }
}

/// `held`: the task waits for this choice. `None`: nothing is offered.
pub(super) fn card(
    shell: &Shell,
    held: bool,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let team = shell.thread.team();
    let offer = model::offer(team.proposal.as_ref()?, &team.picks);
    let mut parts = div().flex().flex_col().flex_none();
    for (ix, part) in offer.parts.iter().enumerate() {
        parts = parts.child(part_row(shell, ix, part, cx));
    }
    let apart = div()
        .flex()
        .items_start()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(
            div()
                .flex_none()
                .mt(px(2.))
                .child(icon(AppIcon::CircleCheck, ICON_SMALL)),
        )
        .child(div().min_w_0().child(offer.apart));
    let start = team_state::gesture(
        shell,
        &Key::Offer,
        ("team-start".into(), offer.start, BtnKind::Primary),
        cx,
        |this, window, cx| answer(this, true, window, cx),
    );
    let alone = team_state::gesture(
        shell,
        &Key::Offer,
        ("team-start-alone".into(), offer.alone, BtnKind::Secondary),
        cx,
        |this, window, cx| answer(this, false, window, cx),
    );
    let notes = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(14.))
        .child(apart)
        .children(offer.fallback.map(small))
        .child(small(offer.cost));
    let (inside, under) = match model::offer_notes_stay(window.viewport_size().height.into()) {
        true => (None, Some(notes)),
        false => {
            let notes = notes.py(px(14.)).border_t_1();
            (Some(notes.border_color(c(theme::BORDER))), None)
        }
    };
    Some(
        frame(held)
            .flex_initial()
            .min_h(px(LEAST))
            .gap(px(14.))
            .child(titled(offer.title, None).flex_none())
            .child(div().flex_none().child(offer.question))
            .child(scrolled(&team.parts_scroll, parts, inside))
            .children(under)
            .children(team_state::failed_line(shell, &Key::Offer).map(|line| line.flex_none()))
            .child(buttons().flex_none().child(start).child(alone)),
    )
}

/// What scrolls between the title and the buttons, closed by a line. Its bar shows whenever
/// something is out of sight, in the margin of the card.
fn scrolled(scroll: &ScrollHandle, parts: Div, notes: Option<Div>) -> Div {
    let list = div()
        .id("team-parts")
        .flex()
        .flex_col()
        .flex_initial()
        .min_h_0()
        .mr(px(-BAR))
        .pr(px(BAR))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(parts)
        .children(notes);
    let bar = Scrollbar::vertical(scroll).mode(ScrollbarMode::Always);
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_initial()
        .min_h_0()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(list)
        .child(div().absolute().inset_0().right(px(-BAR)).child(bar))
}

/// One agent to be: its name and its model, its work, its steps and its files.
fn part_row(shell: &Shell, ix: usize, part: &OfferPart, cx: &mut Context<Shell>) -> Div {
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .pb(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(part.name.clone()),
        )
        .children(part.work.clone().map(|work| {
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(work)
        }))
        .child(small(part.detail.clone()));
    div()
        .flex()
        .items_start()
        .gap(px(14.))
        .py_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex_none()
                .mt(px(3.))
                .child(icon(AppIcon::Agent, ICON)),
        )
        .child(words)
        .child(model_picker(shell, ix, part, cx))
}

/// The model of an agent, and the others of its harness.
fn model_picker(shell: &Shell, ix: usize, part: &OfferPart, cx: &mut Context<Shell>) -> Div {
    let Some(harness) = part.harness else {
        return div().flex_none().child(muted(part.model.clone()));
    };
    let harness = harness.to_string();
    if !harness_models::has_list(&harness) {
        return div().flex_none().child(muted(part.model.clone()));
    }
    harness_models::ensure(&harness, cx);
    let menu = Menu::TeamModel(ix);
    let open = shell.open_menu == Some(menu);
    let busy = shell.thread.team().is_busy(&Key::Offer);
    let id = SharedString::from(format!("team-model-{ix}"));
    let face = button(id, part.model.clone(), BtnKind::Secondary)
        .h(px(PICKER))
        .px(px(10.))
        .gap_2()
        .aria_label(format!("{} : {}", part.model_label, part.model))
        .aria_expanded(open)
        .child(icon(AppIcon::ChevronDown, ICON_SMALL));
    let face = if busy {
        disabled(face)
    } else {
        let asked = harness.clone();
        face.on_click(cx.listener(move |this, _, _, cx| {
            harness_models::refresh(&asked, cx);
            pickers::toggle(this, menu, cx);
        }))
    };
    let list = open.then(|| below(model_menu(&harness, part, cx), true).top(px(PICKER + 6.)));
    div().relative().flex_none().child(face).children(list)
}

fn model_menu(harness: &str, part: &OfferPart, cx: &mut Context<Shell>) -> Stateful<Div> {
    let known = harness_models::known(harness);
    let choices = model::model_choices(part, known.list.as_deref());
    let title = SharedString::from(part.model_label.clone());
    let mut view = menu_box("team-models")
        .role(Role::Menu)
        .aria_label(title.clone())
        .child(menu_title(title));
    for choice in choices {
        let (part, id) = (part.id.clone(), choice.id.clone());
        view = view.child(
            menu_row(
                format!("team-model-pick-{id}"),
                choice.name,
                String::new(),
                choice.on,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let picks = &mut this.thread.team_mut().picks;
                picks.insert(part.clone(), id.clone());
                this.open_menu = None;
                cx.notify();
            })),
        );
    }
    let missing = known.list.is_none().then(|| match known.loading {
        true => tr("ui.loading"),
        false => tr("ui.team.offer.model.none"),
    });
    view.children(missing.map(menu_title))
}

/// `start`: the team, else a single agent. The question does not come back for this plan.
fn answer(shell: &mut Shell, start: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let team = shell.thread.team();
    let Some(proposal) = &team.proposal else {
        return;
    };
    let answer = model::answer(proposal, &team.picks, start);
    let pressed = if start {
        "team-start"
    } else {
        "team-start-alone"
    };
    shell.open_menu = None;
    team_state::ask(
        shell,
        (Key::Offer, pressed.into()),
        window,
        cx,
        move |client, task| client.answer_team(task, &answer),
        |shell, _, _, _, _| reload(shell),
    );
}
