//! The active theme, in the types of GPUI: colors, fonts, text sizes, corners and shadows, named
//! like the tokens of `DESIGN.md`. The values are in `honeypot_view::theme`; do not write a color,
//! a text size or a radius anywhere else (`honeypot-view/tests/styles.rs` fails otherwise).

use gpui_kit::{BoxShadow, Hsla, Pixels, SharedString, StyleRefinement, Styled, point, px, rgb};

pub use honeypot_view::palette::*;
use honeypot_view::theme::active;

/// The color of a role in the active theme.
pub fn c(color: Color) -> Hsla {
    raw(active().color(color))
}

/// A `0xRRGGBB` that a program of the terminal chose. The screens use [`c`].
pub fn raw(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Accent with the 0x33 alpha of the "accent-soft" token.
pub fn accent_soft() -> Hsla {
    c(ACCENT).alpha(0x33 as f32 / 255.0)
}

/// The keyboard focus ring: a 2 px gap, then a 2 px `focus-ring` line. Use it as
/// `.focus_visible(theme::focus_ring)`: it only shows when focus came from the keyboard.
pub fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    let ring = |color: Hsla, spread: f32| shadow(color, 0., 0., spread);
    style.shadow(vec![ring(c(FOCUS_RING), 4.), ring(c(SURFACE), 2.)])
}

fn shadow(color: Hsla, down: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(down)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// A line around a part whose border already says something else: this is the open one.
pub fn outline(color: Color, width: f32) -> Vec<BoxShadow> {
    vec![shadow(c(color), 0., 0., width)]
}

/// Under what floats: menus, dialogs, notices.
pub fn shadow_floating() -> Vec<BoxShadow> {
    let color = c(SCRIM).alpha(active().shadows.floating);
    vec![shadow(color, 10., 15., -3.), shadow(color, 4., 6., -4.)]
}

/// Under the small raised parts of a control.
pub fn shadow_raised() -> Vec<BoxShadow> {
    let color = c(SCRIM).alpha(active().shadows.raised);
    vec![shadow(color, 1., 3., 0.), shadow(color, 1., 2., -1.)]
}

/// Darkens a colour a little, whichever it is: the squares in the head of a task.
pub fn veil(strength: f32) -> Hsla {
    c(SCRIM).alpha(strength)
}

/// Backdrop behind a modal dialog.
pub fn scrim() -> Hsla {
    c(SCRIM).alpha(active().shadows.scrim)
}

// Fonts (the usual ones are bundled, see `fonts.rs`).
pub fn sans() -> SharedString {
    active().fonts.sans.clone().into()
}
/// Of the titles.
pub fn display() -> SharedString {
    active().fonts.display.clone().into()
}
pub fn mono() -> SharedString {
    active().fonts.mono.clone().into()
}

// Radii (DESIGN.md "Shape and spacing").
pub fn radius_tiny() -> Pixels {
    px(active().radii.tiny)
}
pub fn radius_small() -> Pixels {
    px(active().radii.small)
}
pub fn radius() -> Pixels {
    px(active().radii.card)
}
pub fn radius_menu() -> Pixels {
    px(active().radii.menu)
}
pub fn radius_section() -> Pixels {
    px(active().radii.section)
}

// Text sizes (DESIGN.md "Typography").
pub fn text_tiny() -> Pixels {
    px(active().text_sizes.tiny)
}
pub fn text_meta() -> Pixels {
    px(active().text_sizes.meta)
}
pub fn text_log() -> Pixels {
    px(active().text_sizes.log)
}
pub fn text_secondary() -> Pixels {
    px(active().text_sizes.secondary)
}
pub fn text_body() -> Pixels {
    px(active().text_sizes.body)
}
pub fn text_lead() -> Pixels {
    px(active().text_sizes.lead)
}
pub fn text_heading() -> Pixels {
    px(active().text_sizes.heading)
}
pub fn text_title() -> Pixels {
    px(active().text_sizes.title)
}
pub fn text_headline() -> Pixels {
    px(active().text_sizes.headline)
}
pub fn text_page_title() -> Pixels {
    px(active().text_sizes.page_title)
}

/// The greeting of the first-launch guide: the only words of that size, so not part of a theme.
pub fn text_welcome() -> Pixels {
    px(60.)
}

/// Fixed row height of virtualized lists (log, diff).
pub const ROW_HEIGHT: f32 = 20.0;

/// The orange of the Claude logo: the same in every theme.
pub fn claude_logo() -> Hsla {
    rgb(0xd97757).into()
}
