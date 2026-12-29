//! The small pieces the pages of the sheet share.

use gpui_kit::*;

use honeypot_ui::components::*;
use honeypot_ui::theme::{self, Color, c};

/// The title of a part of a page.
pub(super) fn title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_lead())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// The title of a part, and its button at the right.
pub(super) fn title_with(text: impl Into<SharedString>, action: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(title(text).flex_1().min_w_0())
        .child(action)
}

/// A part of a page: its title, then its lines.
pub(super) fn part(title: Div) -> Div {
    div().flex().flex_col().gap_2().child(title)
}

/// A line of a page, in its own box. Its buttons go under its words when there is no room.
pub(super) fn line(yours: bool) -> Div {
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .px(px(14.))
        .py_3()
        .rounded(theme::radius())
        .border_1();
    if yours {
        line.bg(c(theme::YOUR_TURN_BG))
            .border_color(c(theme::YOUR_TURN_BORDER))
    } else {
        line.bg(c(theme::SURFACE)).border_color(c(theme::BORDER))
    }
}

/// The words of a [`line`]: what it is about, then what is said of it.
pub(super) fn words(name: impl Into<SharedString>, text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    let says = (!text.is_empty()).then(|| {
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .line_clamp(3)
            .child(text)
    });
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(2.))
        .min_w(px(180.))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name.into()))
        .children(says)
}

/// The buttons of a [`line`].
pub(super) fn buttons() -> Div {
    div().flex().flex_none().flex_wrap().items_center().gap_2()
}

/// What a line is about, as a picture. `yours`: it waits for the user.
pub(super) fn sign(name: AppIcon, yours: bool) -> Div {
    let (back, ink) = if yours {
        (theme::ACCENT, theme::ON_ACCENT)
    } else {
        (theme::SURFACE_MUTED, theme::TEXT_STRONG_MUTED)
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(theme::radius_small())
        .bg(c(back))
        .child(icon_colored(name, ICON, ink))
}

/// How many things wait for the user.
pub(super) fn badge(n: usize) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(18.))
        .min_w(px(18.))
        .px(px(5.))
        .rounded_full()
        .bg(c(theme::ACCENT))
        .text_color(c(theme::ON_ACCENT))
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD)
        .child(n.to_string())
}

/// A message over the page, on its whole width.
pub(super) fn strip(back: Color, ink: Color) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px(px(28.))
        .py_2()
        .bg(c(back))
        .text_color(c(ink))
        .text_size(theme::text_secondary())
}

/// A page or a part with nothing in it yet.
pub(super) fn nothing(text: impl Into<SharedString>) -> Div {
    div()
        .p_4()
        .rounded(theme::radius())
        .border_1()
        .border_dashed()
        .border_color(c(theme::BORDER_STRONG))
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// A button that waits while the service answers.
pub(super) fn when_free(
    button: Stateful<Div>,
    busy: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    if busy {
        disabled(button)
    } else {
        button.on_click(click)
    }
}
