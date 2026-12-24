//! The row of a background command, in the conversation of an agent and over its message box.

use gpui_kit::*;
use honeypot_core::BackgroundStatus;
use jiff::Timestamp;

use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::BackgroundLine;

/// What runs, for how long or how it ended. `place` tells apart two rows of one command.
pub fn background_row(place: &str, line: &BackgroundLine, working: bool) -> Div {
    let failed = line.status == BackgroundStatus::Failed;
    let color = if failed {
        theme::DANGER
    } else {
        theme::TEXT_SUBTLE
    };
    let mark = if line.runs(working) {
        let id = format!("{place}-background-{}", line.id);
        spinner(SharedString::from(id)).into_any_element()
    } else {
        let name = if line.agent {
            AppIcon::Agent
        } else {
            AppIcon::Terminal
        };
        icon_colored(name, ICON_SMALL, color).into_any_element()
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w_0()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(div().flex_none().child(mark))
        .child(div().min_w_0().truncate().child(line.title()))
        .child(
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(color))
                .child(line.state(working, Timestamp::now())),
        )
}
