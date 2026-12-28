//! The steps of the open task in its head: one small square each, and a tooltip that says which
//! step it is.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::screens::board::measure as pieces;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, Color, c};
use honeypot_view::board::{HeadTone, Measure, Mood, Row, StepSquare, StepState, squares};

/// The most on one line. With more, they are smaller, on two lines.
const LINE: usize = 16;
/// With more, a square would be too small to point at: one bar for all.
const MOST: usize = 80;
/// The width of that bar.
const BAR: f32 = 220.;

/// The colours of the squares on the background of the head.
struct Paint {
    /// Done, in progress, and the outline of what is to do.
    ink: Color,
    todo: Color,
    asks: Color,
    failed: Color,
    /// Around `asks` and `failed`, where the background is too close to them.
    edge: Option<Color>,
}

fn paint(tone: HeadTone, measure: &Measure) -> Paint {
    match tone {
        HeadTone::Going => Paint {
            ink: theme::ON_GOING,
            todo: theme::ON_GOING_MUTED,
            asks: theme::HONEY,
            failed: theme::DANGER_BORDER,
            edge: None,
        },
        HeadTone::Yours => Paint {
            ink: theme::ON_ACCENT,
            todo: theme::ON_ACCENT_MUTED,
            asks: theme::ON_SCRIM,
            failed: theme::DANGER,
            edge: Some(theme::ON_ACCENT),
        },
        HeadTone::Quiet => Paint {
            ink: match measure.mood {
                Mood::Good => theme::SUCCESS,
                _ => theme::RUNNING,
            },
            todo: theme::BORDER_STRONG,
            asks: theme::HONEY,
            failed: theme::DANGER,
            edge: None,
        },
    }
}

/// The side of a square, the space between two, and how many on a line.
fn sizes(count: usize) -> (f32, f32, usize) {
    match count > LINE {
        true => (11., 3., count.div_ceil(2)),
        false => (14., 4., LINE),
    }
}

/// The room the squares take.
pub(super) fn width(measure: &Measure) -> f32 {
    let count = measure.segments.len();
    if count > MOST {
        return BAR;
    }
    let (side, gap, per_line) = sizes(count);
    count.min(per_line) as f32 * (side + gap)
}

/// `faded`: nobody knows whether it is still true.
pub(super) fn step_squares(row: &Row, measure: &Measure, tone: HeadTone, faded: bool) -> Div {
    let all = squares(row, measure);
    if all.len() > MOST {
        return pieces::bar(measure, faded).flex_none().w(px(BAR));
    }
    let (side, gap, per_line) = sizes(all.len());
    let paint = paint(tone, measure);
    let mut lines = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(gap))
        .when(faded, |s| s.opacity(FADED));
    for (y, line) in all.chunks(per_line).enumerate() {
        let line = (line.iter().enumerate())
            .map(|(x, one)| square(y * per_line + x, one, side, &paint).into_any_element());
        lines = lines.child(div().flex().gap(px(gap)).children(line));
    }
    lines
}

fn square(ix: usize, one: &StepSquare, side: f32, paint: &Paint) -> Stateful<Div> {
    let shape = div()
        .id(("step-square", ix))
        .flex_none()
        .size(px(side))
        .rounded(theme::radius_tiny())
        .role(Role::Image)
        .aria_label(one.tip.join(", "));
    let full = |shape: Stateful<Div>, color: Color| {
        shape
            .bg(c(color))
            .when_some(paint.edge, |s, edge| s.border_1().border_color(c(edge)))
    };
    let shape = match one.state {
        StepState::Done => shape.bg(c(paint.ink)),
        StepState::Asks => full(shape, paint.asks),
        StepState::Failed => full(shape, paint.failed),
        StepState::Doing => shape
            .flex()
            .flex_col()
            .justify_end()
            .overflow_hidden()
            .border_1()
            .border_color(c(paint.ink))
            .child(div().w_full().h(relative(0.5)).bg(c(paint.ink))),
        StepState::Todo => shape.border_1().border_color(c(paint.todo)),
        StepState::Added => shape.border_1().border_dashed().border_color(c(paint.todo)),
    };
    with_tooltip_lines(shape, one.tip.iter().cloned().map(Into::into).collect())
}
