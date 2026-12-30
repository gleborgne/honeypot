//! How far a task is: one piece of bar for each step, and the count in words.

use gpui_kit::*;

use honeypot_ui::components::FADED;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Measure, Mood, Segment};

const HEIGHT: f32 = 6.;
const GAP: f32 = 3.;

/// The bar does not shrink under this.
const MIN_WIDTH: f32 = 48.;

/// The dots of a step added on the way.
const DASH: f32 = 4.;
const HOLE: f32 = 3.;

/// `faded`: nobody knows whether it is still true.
pub(in crate::screens) fn bar(measure: &Measure, faded: bool) -> Div {
    drawn(measure, faded, HEIGHT, GAP)
}

/// The same over strong yellow, in the dark of its text.
pub(super) fn bar_on_honey(measure: &Measure) -> Div {
    let ink = Ink {
        done: theme::ON_ACCENT,
        todo: c(theme::ON_ACCENT).alpha(0.18),
        added: c(theme::ON_ACCENT).alpha(0.45),
    };
    pieces(measure, ink, HEIGHT, GAP)
}

#[derive(Clone, Copy)]
struct Ink {
    done: theme::Color,
    todo: Hsla,
    added: Hsla,
}

/// The same on a line of the list.
pub(super) fn small_bar(measure: &Measure, faded: bool) -> Div {
    drawn(measure, faded, 5., 2.)
}

fn drawn(measure: &Measure, faded: bool, height: f32, gap: f32) -> Div {
    let color = match measure.mood {
        Mood::Yours => theme::ACCENT,
        Mood::Good => theme::SUCCESS,
        _ => theme::RUNNING,
    };
    let ink = Ink {
        done: color,
        todo: c(theme::BORDER),
        added: c(theme::BORDER_STRONG),
    };
    pieces(measure, ink, height, gap).opacity(if faded { FADED } else { 1. })
}

fn pieces(measure: &Measure, ink: Ink, height: f32, gap: f32) -> Div {
    let bar = div()
        .flex()
        .flex_1()
        .items_center()
        .gap(px(gap))
        .h(px(height))
        .min_w(px(MIN_WIDTH));
    measure
        .pieces()
        .into_iter()
        .fold(bar, |bar, (segment, count)| {
            bar.child(piece(segment, ink).flex_grow(count as f32))
        })
}

fn piece(segment: Segment, ink: Ink) -> Div {
    let shape = div()
        .flex_basis(px(0.))
        .h_full()
        .min_w(px(2.))
        .overflow_hidden()
        .rounded_full();
    match segment {
        Segment::Done => shape.bg(c(ink.done)),
        // Tall as the others, hollow: done, and still to check.
        Segment::ToCheck => shape.bg(c(ink.done).alpha(0.65)),
        Segment::Doing => shape.bg(c(ink.done).alpha(0.4)),
        Segment::Todo => shape.bg(ink.todo),
        Segment::Added => shape.child(dots(ink.added)),
    }
}

fn dots(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let mut x = bounds.left();
            while x < bounds.right() {
                let width = px(DASH).min(bounds.right() - x);
                let dash = Bounds::new(point(x, bounds.top()), size(width, bounds.size.height));
                window.paint_quad(fill(dash, color));
                x += px(DASH + HOLE);
            }
        },
    )
    .size_full()
}

/// "3 of 9 done", then "+3 steps" when the plan grew.
pub(super) fn words(measure: &Measure) -> Div {
    words_in(measure, theme::TEXT_SUBTLE)
}

/// The same in the blue of what goes on by itself.
pub(super) fn words_going(measure: &Measure) -> Div {
    words_in(measure, theme::RUNNING_TEXT).font_weight(FontWeight::SEMIBOLD)
}

pub(super) fn words_in(measure: &Measure, color: theme::Color) -> Div {
    div()
        .flex()
        .flex_none()
        .gap_2()
        .whitespace_nowrap()
        .text_size(theme::text_meta())
        .text_color(c(color))
        .child(measure.words.clone())
        .children(measure.added.clone())
}
