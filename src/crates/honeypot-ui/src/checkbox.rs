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
    base(id.into(), label.clone(), on)
        .px_1()
        .child(div().min_w_0().child(label))
}

/// Alone at the head of a row that already says what it is about. The caller adds `.on_click(..)`.
pub fn tick(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    base(id.into(), label.into(), on)
}

/// At the head of a group of rows to tick: `None`, some of them are. The caller adds
/// `.on_click(..)`.
pub fn tick_all(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: Option<bool>,
) -> Stateful<Div> {
    let label = label.into();
    let view = match on {
        Some(on) => base(id.into(), label.clone(), on),
        None => framed(id.into(), label.clone(), Toggled::Mixed).child(mark(true, AppIcon::Less)),
    };
    view.child(div().min_w_0().child(label))
}

fn base(id: ElementId, label: SharedString, on: bool) -> Stateful<Div> {
    let toggled = if on { Toggled::True } else { Toggled::False };
    framed(id, label, toggled).child(tick_mark(on))
}

fn framed(id: ElementId, label: SharedString, toggled: Toggled) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .py(px(3.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(toggled),
    )
}

/// The square alone, for a row that is itself the box to tick.
pub fn tick_mark(on: bool) -> Div {
    mark(on, AppIcon::Check)
}

fn mark(on: bool, sign: AppIcon) -> Div {
    let (edge, fill) = if on {
        (theme::TEXT, theme::TEXT)
    } else {
        (theme::BORDER_STRONG, theme::SURFACE)
    };
    div()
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
        .children(on.then(|| icon(sign, 12.)))
}
