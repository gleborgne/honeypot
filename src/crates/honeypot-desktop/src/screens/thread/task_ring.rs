//! The initials of a task in a ring that fills with its steps: the same drawing in the list of the
//! tasks and in the rail it folds into. The colour says who waits for the human and who goes in
//! circles.

use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::*;

use honeypot_ui::components::FADED;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, initials, measure};

/// Across the ring.
pub(super) const RING: f32 = 38.;

/// `place`: where it is drawn, "rail" or "card". `faded`: what the work does now is not known.
pub(super) fn ring(row: &Row, circles: bool, faded: bool, place: &str) -> Div {
    let task = &row.task;
    let (color, border, text) = match row.group {
        Group::YourTurn => (theme::ACCENT, theme::ACCENT, theme::TEXT_STRONG_MUTED),
        _ if circles => (theme::DANGER, theme::DANGER_BORDER, theme::DANGER),
        Group::Moving => (theme::RUNNING, theme::BORDER, theme::TEXT_STRONG_MUTED),
        _ => (theme::TEXT_SUBTLE, theme::BORDER, theme::TEXT_STRONG_MUTED),
    };
    let disc = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(RING))
        .rounded_full()
        .bg(c(theme::SURFACE))
        .text_size(theme::text_tiny())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(text))
        .opacity(if faded { FADED } else { 1. });
    let name = initials(&task.title);
    match measure(row) {
        Some(measure) => disc.child(
            ProgressCircle::new(SharedString::from(format!("ring-{place}-{}", task.id)))
                .value(measure.part_done() * 100.)
                .color(c(color))
                .size(px(RING))
                .child(name),
        ),
        // An empty ring would read as "nothing done": a thin line says nothing of it.
        None => disc.border_1().border_color(c(border)).child(name),
    }
}
