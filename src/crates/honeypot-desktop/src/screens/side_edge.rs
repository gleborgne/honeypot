//! The right edge of a column (the tasks, the open task, the files of a review): drag it to change
//! the width of the column, double-click it to get the usual width back. With the keyboard: Tab,
//! then left and right.

use gpui_kit::*;

use crate::app::Shell;
use crate::prefs;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::Side;

/// Where the mouse can take the edge.
const GRIP: f32 = 7.;
/// One press of an arrow key.
const KEY_STEP: f32 = 16.;

/// The edge being dragged. Nothing is drawn under the mouse.
struct Dragged(Side);

struct Ghost;

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// It lives as long as the drag, wherever the button is released: the file is written once.
impl Drop for Ghost {
    fn drop(&mut self) {
        prefs::keep_side_widths();
    }
}

/// `column`, `width` wide, with an edge to drag.
pub fn with_edge(side: Side, width: f32, column: Div, cx: &mut Context<Shell>) -> Div {
    let (name, label) = match side {
        Side::Summary => ("edge-summary", "ui.thread.edge.summary"),
        Side::Tasks => ("edge-tasks", "ui.thread.edge.tasks"),
        Side::Task => ("edge-task", "ui.thread.edge.task"),
        Side::ReviewFiles => ("edge-review-files", "ui.review.files_edge"),
    };
    let edge = focusable(with_tooltip(div().id(name), tr("ui.thread.edge.tip")))
        .group(name)
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(px(GRIP))
        .flex()
        .justify_end()
        .cursor_col_resize()
        .role(Role::Splitter)
        .aria_label(tr(label))
        .child(
            div()
                .w(px(2.))
                .h_full()
                .group_hover(name, |s| s.bg(c(theme::TEXT_SUBTLE))),
        )
        .on_drag(Dragged(side), |_, _, _, cx| cx.new(|_| Ghost))
        .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
            if event.click_count() == 2 {
                prefs::set_side_width(side, side.usual());
                prefs::keep_side_widths();
                cx.notify();
            }
        }))
        .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
            let step = match event.keystroke.key.as_str() {
                "left" => -KEY_STEP,
                "right" => KEY_STEP,
                _ => return,
            };
            // From what is on screen: a small window may show less than what was chosen.
            prefs::set_side_width(side, width + step);
            prefs::keep_side_widths();
            cx.stop_propagation();
            cx.notify();
        }));
    div()
        .relative()
        .flex_none()
        .h_full()
        .child(column)
        .child(edge)
        .on_drag_move(
            cx.listener(move |_, event: &DragMoveEvent<Dragged>, _, cx| {
                if event.drag(cx).0 != side {
                    return;
                }
                let width = event.event.position.x - event.bounds.left();
                prefs::set_side_width(side, f32::from(width));
                cx.notify();
            }),
        )
}
