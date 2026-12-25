//! The steps of a task, one piece each: done, in progress, to do, added on the way.

use gpui_kit::*;

use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Measure, Mood, Segment};

const HEIGHT: f32 = 6.;
/// Past this, the pieces would be thinner than the space between them.
const MOST: usize = 24;

/// It takes the room it is given.
pub(super) fn measure_bar(measure: &Measure) -> Div {
    let color = match measure.mood {
        Mood::Yours => theme::ACCENT,
        Mood::Good => theme::SUCCESS,
        Mood::Plain | Mood::Alert => theme::RUNNING,
    };
    let mut bar = div().flex().flex_1().items_center().gap(px(3.));
    for (segment, steps) in measure.pieces(MOST) {
        let piece = div().h(px(HEIGHT)).rounded(theme::radius_tiny());
        let piece = match segment {
            Segment::Done => piece.bg(c(color)),
            Segment::Doing => piece.bg(c(color).opacity(0.4)),
            Segment::Todo => piece.bg(c(theme::BORDER)),
            Segment::Added => piece.child(dots()),
        };
        let grow = f32::from(u16::try_from(steps).unwrap_or(u16::MAX));
        bar = bar.child(grows(piece, grow));
    }
    bar
}

fn grows(mut piece: Div, by: f32) -> Div {
    let style = piece.style();
    style.flex_grow = Some(by);
    style.flex_shrink = Some(1.);
    style.flex_basis = Some(relative(0.).into());
    piece.min_w(px(1.))
}

/// "Added on the way": a dotted piece.
fn dots() -> impl IntoElement {
    let paint = |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let mut left = bounds.left();
        while left < bounds.right() {
            let width = px(4.).min(bounds.right() - left);
            let dot = Bounds::new(point(left, bounds.top()), size(width, bounds.size.height));
            window.paint_quad(fill(dot, c(theme::BORDER_STRONG)));
            left += px(7.);
        }
    };
    canvas(|_, _, _| (), paint).size_full()
}
