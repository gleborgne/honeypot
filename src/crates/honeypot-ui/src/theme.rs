//! Design tokens. One place for every color, radius, font and size, named like the tokens of
//! `DESIGN.md` (kebab-case there, SCREAMING_SNAKE here). Do not write a hex value anywhere else.

use gpui_kit::{BoxShadow, Hsla, Pixels, StyleRefinement, Styled, hsla, point, px, rgb};

/// `0xRRGGBB` to a GPUI color.
pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub use honeypot_view::palette::*;

/// Accent with the 0x33 alpha of the "accent-soft" token.
pub fn accent_soft() -> Hsla {
    let mut color = c(ACCENT);
    color.a = 0x33 as f32 / 255.0;
    color
}

/// The keyboard focus ring: a 2 px white gap, then a 2 px `focus-ring` line. Use it as
/// `.focus_visible(theme::focus_ring)`: it only shows when focus came from the keyboard.
pub fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    let ring = |color: Hsla, spread: f32| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: false,
    };
    style.shadow(vec![ring(c(FOCUS_RING), 4.), ring(c(SURFACE), 2.)])
}

/// Backdrop behind a modal dialog.
pub fn scrim() -> Hsla {
    hsla(0.0, 0.0, 0.0, 0.35)
}

// Fonts (bundled, see `fonts.rs`).
pub const SANS: &str = "IBM Plex Sans";
pub const MONO: &str = "IBM Plex Mono";

// Radii (DESIGN.md "Shape and spacing").
pub fn radius_small() -> Pixels {
    px(8.)
}
pub fn radius() -> Pixels {
    px(10.)
}
pub fn radius_menu() -> Pixels {
    px(12.)
}
pub fn radius_section() -> Pixels {
    px(14.)
}

// Type sizes.
pub const TEXT_BODY: f32 = 14.0;
pub const TEXT_SECONDARY: f32 = 13.0;
pub const TEXT_META: f32 = 12.0;
pub const TEXT_LOG: f32 = 12.5;
pub const TEXT_PAGE_TITLE: f32 = 26.0;

/// Fixed row height of virtualized lists (log, diff).
pub const ROW_HEIGHT: f32 = 20.0;
