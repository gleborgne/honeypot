//! Hexagons, drawn: the cells of the first-launch guide.

use gpui_kit::*;
use honeypot_view::honeycomb::{outline, width};

use crate::theme::{self, c};

/// Honey, from light to dark, across what it fills.
pub fn honey() -> Background {
    linear_gradient(
        135.,
        linear_color_stop(c(theme::HONEY), 0.),
        linear_color_stop(c(theme::HONEY_DEEP), 1.),
    )
}

/// The whole welcome page.
pub fn honey_page() -> Background {
    linear_gradient(
        120.,
        linear_color_stop(c(theme::HONEY), 0.),
        linear_color_stop(c(theme::HONEY_END), 1.),
    )
}

fn hexagon(bounds: Bounds<Pixels>, mut path: PathBuilder) -> Option<Path> {
    let middle = bounds.center();
    let at = |(x, y): (f32, f32)| point(middle.x + px(x), middle.y + px(y));
    for (i, corner) in outline(f32::from(bounds.size.height) / 2.)
        .iter()
        .enumerate()
    {
        if i == 0 {
            path.move_to(at(corner.from));
        } else {
            path.line_to(at(corner.from));
        }
        path.curve_to(at(corner.to), at(corner.corner));
    }
    path.close();
    path.build().ok()
}

/// A hexagon as large as its parent, behind what comes after it.
pub fn shape(fill: impl Into<Background>, edge: Option<(f32, Hsla)>) -> impl IntoElement {
    let fill = fill.into();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if let Some(path) = hexagon(bounds, PathBuilder::fill()) {
                window.paint_path(path, fill);
            }
            if let Some((thickness, color)) = edge
                && let Some(path) = hexagon(bounds, PathBuilder::stroke(px(thickness)))
            {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .size_full()
}

/// The box of a hexagon of this radius. What is put in it stands in its middle.
pub fn cell(radius: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .items_center()
        .justify_center()
        .w(px(width(radius)))
        .h(px(2. * radius))
}

/// Puts the box of a hexagon of this radius around (`x`, `y`) of its parent.
pub fn placed(cell: Div, radius: f32, (x, y): (f32, f32)) -> Div {
    cell.absolute()
        .left(px(x - width(radius) / 2.))
        .top(px(y - radius))
}
