//! "Ask for a review at the end", where a task starts: the window of a new task, the page that
//! prepares one, the window that launches one.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::cards::small;
use crate::app::Shell;
use crate::screens::pickers::Place;
use honeypot_client::ReviewAtLaunch;
use honeypot_ui::checkbox::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review as model;

/// Under the box: where its label begins.
const INDENT: f32 = 28.;

/// Notes the answer in the form it belongs to.
pub type Ticked = fn(&mut Shell, bool);

/// The last answer is the one given for this project.
fn known(shell: &Shell, place: Place, project: Option<&ProjectId>) -> Option<ReviewAtLaunch> {
    let known = place.side(shell).client.review_at_launch(project?);
    known.ok().flatten()
}

/// What the launch says of the review: what the box shows.
pub fn answer(
    shell: &Shell,
    place: Place,
    project: Option<&ProjectId>,
    chosen: Option<bool>,
) -> Option<bool> {
    model::launch_answer(known(shell, place, project).as_ref(), chosen)
}

/// `chosen`: what the human answered in this form. `None`: this service has no such reviews, or
/// it is not known yet.
pub fn option(
    shell: &Shell,
    place: Place,
    project: Option<&ProjectId>,
    chosen: Option<bool>,
    set: Ticked,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let words = model::at_launch(known(shell, place, project).as_ref(), chosen)?;
    let on = words.ticked;
    let tick = checkbox("launch-review", words.label.clone(), on);
    let tick = if words.problem.is_some() {
        disabled(tick)
    } else {
        tick.on_click(cx.listener(move |shell, _, _, cx| {
            set(shell, !on);
            cx.notify();
        }))
    };
    let model = words.model.clone().map(|model| {
        let label = format!("{model}. {}", words.model_hint);
        let model = div()
            .id("launch-review-model")
            .flex_none()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .aria_label(label)
            .child(model);
        with_tooltip(model, words.model_hint.clone().into())
    });
    let problem = words.problem.clone().map(|text| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::DANGER))
            .child(text)
    });
    let under = [Some(words.detail.clone()), words.cost, words.fallback];
    let under = under.into_iter().flatten().map(|text| small().child(text));
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .child(div().flex().flex_1().min_w(px(240.)).child(tick))
                    .children(model),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .pl(px(INDENT))
                    .children(under)
                    .children(problem),
            ),
    )
}
