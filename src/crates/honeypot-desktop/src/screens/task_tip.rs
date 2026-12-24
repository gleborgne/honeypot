//! The card shown when the pointer rests on a task: in the list and the rail of the Thread, and on
//! the Board. It opens beside a narrow task and under a wide one, so that it does not cover the
//! buttons of the task.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::decisions::{kind_colors, kind_icon};
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::task_preview::{Part, TaskPreview, task_preview};

/// GPUI lays a tooltip out at its min-content size: text that wraps needs a fixed width.
const WIDTH: f32 = 400.;
/// Between the task and the card.
const GAP: f32 = 8.;

enum Place {
    /// On the right of the task, this far from the pointer.
    Beside(Pixels),
    /// Under this part of the window, or above it when there is more room there.
    Under(Bounds<Pixels>),
}

struct TaskTip {
    preview: TaskPreview,
    place: Place,
}

impl Render for TaskTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let card = body(&self.preview);
        let tip = div().font_family(theme::sans());
        match self.place {
            Place::Beside(offset) => tip.pl(offset).child(card),
            Place::Under(target) => tip.child(
                anchored()
                    .attach(target, Anchor::BottomLeft)
                    .anchor(Anchor::TopLeft)
                    .offset(point(Pixels::ZERO, px(GAP)))
                    .child(card),
            ),
        }
    }
}

/// Shows the preview of `row` beside `element` when the pointer rests on it. A button inside keeps
/// its own tooltip: GPUI shows the innermost one.
pub fn with_task_tip(element: Stateful<Div>, row: &Row, shell: &Shell) -> Stateful<Div> {
    // GPUI places a tooltip from the pointer: the right edge of the element says how far to push.
    with_tip(element, row, shell, |bounds, pointer| {
        Place::Beside((bounds.right() - pointer.x).max(Pixels::ZERO) + px(GAP))
    })
}

/// The same for an element that leaves no room beside it, as on the Board: the card opens under
/// it, at the pointer, or above it at the bottom of the window.
pub fn with_task_tip_under(element: Stateful<Div>, row: &Row, shell: &Shell) -> Stateful<Div> {
    with_tip(element, row, shell, |bounds, pointer| {
        Place::Under(Bounds::new(
            point(pointer.x, bounds.top()),
            size(Pixels::ZERO, bounds.size.height),
        ))
    })
}

fn with_tip(
    element: Stateful<Div>,
    row: &Row,
    shell: &Shell,
    place: fn(Bounds<Pixels>, Point<Pixels>) -> Place,
) -> Stateful<Div> {
    let preview = task_preview(row, |id| shell.store.project_name(id));
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measured = bounds.clone();
    element
        .relative()
        .child(
            canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .tooltip(move |window, cx| {
            let place = place(bounds.get(), window.mouse_position());
            let preview = preview.clone();
            cx.new(|_| TaskTip { preview, place }).into()
        })
}

fn body(preview: &TaskPreview) -> Div {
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
                .font_family(theme::mono())
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(preview.links.join(" · ")),
        )
        .child(
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(3)
                .text_ellipsis()
                .child(preview.title.clone()),
        )
        .children(
            preview
                .description
                .clone()
                .map(|text| div().text_color(c(theme::TEXT_STRONG_MUTED)).child(text)),
        )
        .children((!preview.parts.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .children(preview.parts.iter().map(part))
        }))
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
