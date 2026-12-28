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
/// `ink`: the colour of the ring, where its own would not be seen.
pub(super) fn ring(
    row: &Row,
    circles: bool,
    faded: bool,
    ink: Option<theme::Color>,
    place: &str,
) -> Div {
    let task = &row.task;
    let (color, border, text) = match row.group {
        Group::YourTurn => (theme::ACCENT, theme::ACCENT, theme::TEXT_STRONG_MUTED),
        _ if circles => (theme::DANGER, theme::DANGER_BORDER, theme::DANGER),
        Group::Moving => (theme::RUNNING, theme::BORDER, theme::TEXT_STRONG_MUTED),
        _ => (theme::TEXT_SUBTLE, theme::BORDER, theme::TEXT_STRONG_MUTED),
    };
    // On a strong colour, the disc lets it through: the ink reads on it in every theme.
    let (color, text) = ink.map_or((color, text), |ink| (ink, ink));
    let back = ink.map_or(c(theme::SURFACE), |_| transparent_black());
    let disc = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(RING))
        .rounded_full()
        .bg(back)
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
