//! The cards of a review: their frame, the one of a review in progress, and the page that sets the
//! report of an agent beside what another one says of it.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review::Running;

/// From this width of the page, the report and the remarks stand side by side.
const SIDE_BY_SIDE: f32 = 1080.;
/// Between the cards.
const GAP: f32 = 18.;

/// The white card of a report or of a review.
pub fn frame() -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .p_5()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
}

/// The title of a card, and what is said at its right.
pub fn head(title: impl IntoElement, beside: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x_3()
        .child(
            div()
                .flex_1()
                .min_w(px(160.))
                .text_size(theme::text_lead())
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(small().child(beside.into()))
}

pub(super) fn small() -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
}

pub fn running(running: &Running) -> Div {
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_none()
                .text_color(c(theme::RUNNING))
                .child(spinner("review-running")),
        )
        .child(running.title.clone());
    frame()
        .gap_2()
        .child(head(title, running.since.clone().unwrap_or_default()))
        .child(running.text.clone())
        .children(
            running
                .readers
                .iter()
                .map(|text| small().child(text.clone())),
        )
        .children(running.fallback.clone().map(|text| small().child(text)))
}

/// The report at the left, what is said of it at the right; one under the other when the page is
/// narrow. `width`: the room of the page.
pub fn side_by_side(report: impl IntoElement, said: Option<AnyElement>, width: f32) -> Div {
    let wide = width >= SIDE_BY_SIDE && said.is_some();
    let part = |share: f32| {
        let mut part = div().min_w_0();
        if wide {
            let style = part.style();
            (style.flex_grow, style.flex_shrink) = (Some(share), Some(1.));
            style.flex_basis = Some(px(0.).into());
        }
        part
    };
    div()
        .flex()
        .w_full()
        .gap(px(GAP))
        .map(|page| match wide {
            true => page.items_start(),
            false => page.flex_col(),
        })
        .child(part(2.).child(report))
        .children(said.map(|said| part(3.).child(said)))
}
