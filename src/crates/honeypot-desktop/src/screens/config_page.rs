//! What every page of the configuration shares: its width, its title and the line under it, what
//! the last save came to. A page that needs a look of its own changes it here, for all of them.

use gpui_kit::*;

use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};

/// Reading width of a page.
pub const WIDTH: f32 = 960.;
/// The tables of several machines need more room than the forms.
pub const WIDE: f32 = 1200.;

/// The column of a page. Its first child is the [`head`].
pub fn page() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(WIDTH))
        .p_6()
}

/// The title, `status` beside it, the action of the page at the right, and the line under them.
pub fn head(
    title: impl Into<SharedString>,
    lead: Option<SharedString>,
    status: Option<Div>,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(page_title(title))
                        .children(status),
                )
                .children(lead.map(muted)),
        )
        .children(action)
}

/// The page, centred, in what scrolls.
pub fn scroller(id: &'static str, page: Div) -> AnyElement {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

/// The title of a card with its action at the right. The action does not make the line higher:
/// the titles of all the cards start at the same place.
pub fn card_head(title: impl Into<SharedString>, action: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(18.))
        .child(div().flex_1().min_w_0().child(section_label(title)))
        .child(action)
}

/// What went wrong, beside the title or under a field.
pub fn failed(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(text.into())
}
