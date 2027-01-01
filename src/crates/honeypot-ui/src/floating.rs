//! The place of what floats over the page beside its button or the mouse: menus, small forms. Inside
//! the window, over everything around, and it appears as [`crate::motion`] says.
//!
//! The previews that open when the mouse stays on something are not menus: they do not move.

use gpui_kit::*;

use crate::motion::{self, MENU, MENU_UP};

/// From the edge of the window.
const MARGIN: f32 = 8.;

/// `content` with its corner `anchor` where this is put.
pub fn floating(anchor: Anchor, content: impl Styled + Element) -> Deferred {
    place(anchored().anchor(anchor), anchor, content)
}

/// `content` under the mouse, which is `at`.
pub fn floating_at(at: Point<Pixels>, content: impl Styled + Element) -> Deferred {
    place(anchored().position(at), Anchor::TopLeft, content)
}

fn place(place: Anchored, anchor: Anchor, content: impl Styled + Element) -> Deferred {
    let up = matches!(
        anchor,
        Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight
    );
    // Another menu at the same place appears too.
    let id = content
        .id()
        .map_or("floating".into(), |id| ElementId::from((id, "appears")));
    let content = motion::appear(id, if up { MENU_UP } else { MENU }, content);
    deferred(place.snap_to_window_with_margin(px(MARGIN)).child(content))
}
