//! The controls of a form: fields, sections, chips and text inputs.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};

/// A labelled field of a form, with an optional hint under it.
pub fn field(label: SharedString, hint: Option<SharedString>, control: impl IntoElement) -> Div {
    let mut f = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(label),
        )
        .child(control);
    if let Some(hint) = hint {
        f = f.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint),
        );
    }
    f
}

/// A chip that can be picked, with an optional icon.
pub fn pick(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    choice(id, label, selected)
}

/// A section of a form: a title and its fields.
pub fn form_section(title: SharedString, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(body)
}

/// A red line under a field.
pub fn field_error(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_start()
        .gap_1()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::DANGER))
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon(AppIcon::CircleAlert, 12.)),
        )
        .child(div().flex_1().min_w_0().child(text.into()))
}

/// A one-line text input with a value, redrawing the screen on every change.
pub fn text_input(
    value: &str,
    placeholder: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Entity<InputState> {
    let value = value.to_owned();
    let input = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        state.set_value(value, window, cx);
        state
    });
    cx.subscribe_in(
        &input,
        window,
        |_: &mut Shell, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    input
}
