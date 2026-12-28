//! The pieces of the column beside the conversation: a heading with its count and its tools, a
//! line that opens something, a line that folds a list.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::home_state::Part;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};

/// How far a line goes out of the column on both sides, for its hover to frame its text.
const OUT: f32 = 10.;

/// A heading and how many things are under it, with the icons at its right.
pub(super) fn heading(
    title: SharedString,
    count: impl Into<SharedString>,
    tools: Vec<AnyElement>,
) -> Div {
    let count: SharedString = count.into();
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(28.))
        .child(
            div()
                .flex()
                .flex_1()
                .flex_wrap()
                .min_w_0()
                .items_baseline()
                .gap_x_1p5()
                .child(
                    div()
                        .font_family(theme::display())
                        .text_size(theme::text_heading())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .children((!count.is_empty()).then(|| muted(count))),
        )
        .children(tools)
}

/// A heading over its lines.
pub(super) fn section(heading: Div) -> Div {
    div().flex().flex_col().gap_1().min_w_0().child(heading)
}

/// What a line says: its name, then in grey what goes with it, and a time at the right.
#[derive(Default)]
pub(super) struct Said {
    pub(super) title: SharedString,
    pub(super) note: Option<SharedString>,
    pub(super) when: SharedString,
    /// Its name is what matters most in the list.
    pub(super) strong: bool,
}

/// The line itself, without a click.
pub(super) fn line(sign: impl IntoElement, said: Said) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(34.))
        .min_w_0()
        .mx(px(-OUT))
        .px(px(OUT))
        .py(px(5.))
        .rounded(theme::radius_small())
        .child(div().flex_none().child(sign))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_baseline()
                .gap_1p5()
                .overflow_hidden()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(said.note.is_some(), |s| {
                            s.flex_shrink_0().max_w(relative(0.7))
                        })
                        .when(said.strong, |s| s.font_weight(FontWeight::SEMIBOLD))
                        .child(said.title),
                )
                .children(said.note.map(|note| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(note)
                })),
        )
        .children((!said.when.is_empty()).then(|| {
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(said.when)
        }))
}

/// A line that opens something.
pub(super) fn opening(
    id: impl Into<ElementId>,
    sign: impl IntoElement,
    said: Said,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let name = match &said.note {
        Some(note) => SharedString::from(format!("{}, {note}", said.title)),
        None => said.title.clone(),
    };
    focusable(
        line(sign, said)
            .id(id)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))),
    )
}

/// The line that shows or hides a part of a list.
pub(super) fn fold(
    shell: &Shell,
    part: Part,
    title: SharedString,
    note: Option<SharedString>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let open = shell.thread.home().open.contains(&part);
    let sign = icon_colored(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON,
        theme::TEXT_SUBTLE,
    );
    let said = Said {
        title,
        note,
        ..Said::default()
    };
    opening(
        SharedString::from(format!("fold-{part:?}")),
        sign,
        said,
        cx,
        move |this, _, cx| {
            this.thread.home_mut().toggle(part);
            cx.notify();
        },
    )
    .aria_expanded(open)
}

pub(super) fn rule() -> Div {
    div().flex_none().w_full().h(px(1.)).bg(c(theme::BORDER))
}
