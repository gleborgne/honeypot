//! The cards around the timeline of a team: an agent that failed, two versions to settle, a file
//! that changes in two copies, and what an agent gave back.

use gpui_kit::*;
use honeypot_core::ExecutionId;

use super::reload;
use super::team_page::{buttons, frame, small, titled};
use super::team_state::{self, Key};
use crate::app::Shell;
use honeypot_client::WhichVersions;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::team::{
    Choice, DownCard, HandBackCard, SharedCard, TeamPage, VersionsCard, Weight,
};

/// From this width, a shared file and what an agent gave back stand side by side.
const PAIR: f32 = 1080.;
/// The names of the lines of what an agent gave back.
const LABEL: f32 = 60.;

/// An agent failed: why, what it left, and what the human can do.
pub(super) fn down(
    shell: &Shell,
    run: &ExecutionId,
    card: &DownCard,
    cx: &mut Context<Shell>,
) -> Div {
    let key = Key::down(card);
    let mut choices = buttons();
    for (ix, choice) in card.choices.iter().enumerate() {
        choices = choices.child(choose(shell, run, card, (ix, choice), cx));
    }
    let does = card.choices.iter().map(|choice| small(choice.does.clone()));
    frame(true)
        .gap(px(10.))
        .child(titled(card.title.clone(), Some(card.at.clone())))
        .child(selectable(
            format!("team-down-{}", card.agent),
            card.text.clone(),
        ))
        .children(team_state::failed_line(shell, &key))
        .child(choices)
        .child(div().flex().flex_col().gap_1().children(does))
}

fn choose(
    shell: &Shell,
    run: &ExecutionId,
    card: &DownCard,
    (ix, choice): (usize, &Choice),
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let kind = match choice.weight {
        Weight::Main => BtnKind::Primary,
        Weight::Plain => BtnKind::Secondary,
        Weight::Quiet => BtnKind::Ghost,
    };
    let id = SharedString::from(format!("team-choice-{}-{ix}", card.agent));
    let key = Key::down(card);
    let (run, agent, wanted) = (run.clone(), card.agent.clone(), choice.choice);
    let failure = card.request.clone();
    let (asked, pressed) = (key.clone(), id.clone());
    team_state::gesture(
        shell,
        &key,
        (id, choice.label.clone(), kind),
        cx,
        move |this, window, cx| {
            let (run, agent, failure) = (run.clone(), agent.clone(), failure.clone());
            team_state::ask(
                this,
                (asked.clone(), pressed.clone()),
                window,
                cx,
                move |client, task| {
                    client.choose_for_agent(task, &run, &agent, failure.as_ref(), wanted)
                },
                |shell, _, (), _, _| reload(shell),
            );
        },
    )
}

/// Two versions wait for the human: they are compared first.
pub(super) fn versions(shell: &mut Shell, card: &VersionsCard, cx: &mut Context<Shell>) -> Div {
    let id = SharedString::from("team-versions-compare");
    let compare = card_button(button_with_icon(
        id.clone(),
        AppIcon::Compare,
        card.compare.clone(),
        BtnKind::Primary,
    ));
    let compare = opens(shell, compare, id, card.which.clone(), cx);
    frame(true)
        .gap(px(10.))
        .child(titled(card.title.clone(), Some(card.at.clone())))
        .child(selectable("team-versions-text", card.text.clone()))
        .child(buttons().child(compare))
        .child(small(card.kept.clone()))
        .children(card.more.clone().map(small))
}

/// What asks for nothing: the files in two copies, then what the agents gave back. `width`: the
/// room of the cards.
pub(super) fn left(
    shell: &mut Shell,
    page: &TeamPage,
    width: f32,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut shared: Vec<Div> = Vec::new();
    for (ix, card) in page.shared.iter().enumerate() {
        shared.push(shared_file(shell, ix, card, cx));
    }
    let backs = page.hand_backs.iter().map(hand_back);
    if shared.is_empty() || page.hand_backs.is_empty() || width < PAIR {
        let cards = shared.into_iter().chain(backs);
        return cards.map(IntoElement::into_any_element).collect();
    }
    let column = |cards: Vec<Div>| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(18.))
            .children(cards)
    };
    let pair = div()
        .flex()
        .flex_none()
        .items_start()
        .gap(px(18.))
        .child(column(shared))
        .child(column(backs.collect()));
    vec![pair.into_any_element()]
}

fn shared_file(shell: &mut Shell, ix: usize, card: &SharedCard, cx: &mut Context<Shell>) -> Div {
    let compare = card.compare.as_ref().map(|compare| {
        let id = SharedString::from(format!("team-compare-{ix}"));
        let face = button(id.clone(), compare.label.clone(), BtnKind::Secondary)
            .font_weight(FontWeight::SEMIBOLD)
            .h(px(28.))
            .px(px(10.))
            .aria_label(compare.spoken.clone());
        opens(shell, face, id, compare.which.clone(), cx)
    });
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_1()
                .child(
                    div()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(card.path.clone()),
                )
                .child(div().min_w_0().child(card.text.clone())),
        )
        .child(small(card.detail.clone()));
    frame(false).child(
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .mt(px(2.))
                    .child(icon(AppIcon::Files, ICON)),
            )
            .child(words)
            .children(compare),
    )
}

/// A button that opens a comparison: the keyboard comes back to it.
fn opens(
    shell: &mut Shell,
    face: Stateful<Div>,
    id: SharedString,
    which: WhichVersions,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let handle = shell.thread.team_mut().handle(&id, cx);
    face.track_focus(&handle)
        .on_click(cx.listener(move |this, _, window, cx| {
            team_state::open_compare(this, which.clone(), id.clone(), window, cx);
        }))
}

/// What an agent said it did, and the files HoneyPot saw it change.
fn hand_back(card: &HandBackCard) -> Div {
    let id = &card.agent;
    let lines = card.lines.iter().enumerate().map(|(ix, line)| {
        let text = line.text.iter().enumerate();
        let text = text.map(|(n, text)| selectable(format!("back-{id}-{ix}-{n}"), text.clone()));
        div()
            .flex()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .min_w(px(LABEL))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(line.label.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .children(text),
            )
    });
    let files = card.files.clone().map(|files| {
        let line = small(files).id(SharedString::from(format!("back-files-{id}")));
        let paths = card.paths.iter().cloned().map(SharedString::from);
        div()
            .flex()
            .child(with_tooltip_lines(line, paths.collect()))
    });
    frame(false)
        .gap(px(10.))
        .child(titled(card.title.clone(), Some(card.at.clone())))
        .children(lines)
        .children(files)
}
