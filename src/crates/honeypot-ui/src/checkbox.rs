//! A box to tick, with its label: one of several things that go together.

use gpui_kit::*;

use crate::components::{AppIcon, focusable, icon};
use crate::theme::{self, c};

/// The caller adds `.on_click(..)`.
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    let label = label.into();
    let (edge, fill) = if on {
        (theme::TEXT, theme::TEXT)
    } else {
        (theme::BORDER_STRONG, theme::SURFACE)
    };
    let square = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(theme::radius_tiny())
        .border_1()
        .border_color(c(edge))
        .bg(c(fill))
        .text_color(c(theme::SURFACE))
        .children(on.then(|| icon(AppIcon::Check, 12.)));
    focusable(
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .py(px(3.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False }),
    )
    .child(square)
    .child(div().min_w_0().child(label))
}
