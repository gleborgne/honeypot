//! The card shown when the pointer rests on a task that waits for the human. It opens beside the
//! task, so that it never covers the buttons of the list.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use crate::screens::decisions::{kind_colors, kind_icon};
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::request_preview::{Part, RequestPreview};

/// GPUI lays a tooltip out at its min-content size: text that wraps needs a fixed width.
const WIDTH: f32 = 400.;
/// Between the task and the card.
const GAP: f32 = 8.;

struct RequestTip {
    preview: RequestPreview,
    /// From the pointer to the place of the card.
    offset: Pixels,
}

impl Render for RequestTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .pl(self.offset)
            .font_family(theme::sans())
            .child(body(&self.preview))
    }
}

/// Shows `preview` beside `element` when the pointer rests on it.
pub(super) fn with_request_tip(element: Stateful<Div>, preview: RequestPreview) -> Stateful<Div> {
    // GPUI places a tooltip from the pointer: the right edge of the element says how far to push.
    let right = Rc::new(Cell::new(Pixels::ZERO));
    let measured = right.clone();
    element
        .relative()
        .child(
            canvas(
                move |bounds, _, _| measured.set(bounds.right()),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .tooltip(move |window, cx| {
            let offset = (right.get() - window.mouse_position().x).max(Pixels::ZERO) + px(GAP);
            let preview = preview.clone();
            cx.new(|_| RequestTip { preview, offset }).into()
        })
}

fn body(preview: &RequestPreview) -> Div {
    let badge = preview.kind.map(|kind| {
        let (bg, fg) = kind_colors(kind);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded_full()
            .bg(c(bg))
            .child(icon_colored(kind_icon(kind), ICON_SMALL, fg))
    });
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .children(badge)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .child(preview.heading.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(preview.when.clone()),
        );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w(px(WIDTH))
        .p_3()
        .rounded(theme::radius())
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .shadow(theme::shadow_floating())
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT))
        .child(head)
        .child(
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(3)
                .text_ellipsis()
                .child(preview.title.clone()),
        )
        .children(preview.parts.iter().map(part))
}

fn part(part: &Part) -> Div {
    match part {
        Part::Text(text) => div().child(text.clone()),
        Part::Note(text) => muted(text.clone()),
        Part::Warning(text) => div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_color(c(theme::DANGER))
            .child(icon_colored(AppIcon::Failure, ICON_SMALL, theme::DANGER))
            .child(div().flex_1().min_w_0().child(text.clone())),
        Part::Code(lines) => lines.iter().fold(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE_SOFT))
                .border_1()
                .border_color(c(theme::BORDER))
                .font_family(theme::mono())
                .text_size(theme::text_meta()),
            |block, line| block.child(div().min_w_0().child(line.clone())),
        ),
        Part::Choices(items) => list(items, |_| "•".into()),
        Part::Steps(items) => list(items, |ix| format!("{}.", ix + 1)),
    }
}

/// One item per line, after its mark. The "…" that ends a cut list takes none.
fn list(items: &[String], mark: impl Fn(usize) -> String) -> Div {
    let mut list = div().flex().flex_col().gap_1();
    for (ix, item) in items.iter().enumerate() {
        let mark = if item == "…" {
            String::new()
        } else {
            mark(ix)
        };
        list = list.child(
            div()
                .flex()
                .gap_1p5()
                .child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(mark),
                )
                .child(div().flex_1().min_w_0().child(item.clone())),
        );
    }
    list
}
