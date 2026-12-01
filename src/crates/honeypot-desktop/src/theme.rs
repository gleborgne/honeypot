//! Design tokens. One place for every color, radius, font and size, named like the tokens of
//! `DESIGN.md` (kebab-case there, SCREAMING_SNAKE here). Do not write a hex value anywhere else.

use gpui_kit::{Hsla, Pixels, hsla, px, rgb};

/// `0xRRGGBB` to a GPUI color.
pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

// Colors (DESIGN.md "Color tokens").
pub const BG: u32 = 0xF6F5F1;
pub const SURFACE: u32 = 0xFFFFFF;
pub const SURFACE_SOFT: u32 = 0xFCFBF8;
pub const SURFACE_MUTED: u32 = 0xF1EFE9;
/// Kanban column background and lane track.
pub const COLUMN: u32 = 0xEFEDE7;
pub const TEXT: u32 = 0x1C1B19;
pub const TEXT_STRONG_MUTED: u32 = 0x3D3A34;
pub const TEXT_SUBTLE: u32 = 0x6A665E;
pub const PLACEHOLDER: u32 = 0x76726A;
pub const BORDER: u32 = 0xE4E1D9;
pub const BORDER_STRONG: u32 = 0xD6D2C8;
pub const ACCENT: u32 = 0xE9A422;
pub const LINK: u32 = 0x7A4B00;
pub const LINK_HOVER: u32 = 0x4F3000;
pub const RUNNING: u32 = 0x3E7BFA;
pub const RUNNING_BG: u32 = 0xEEF4FF;
pub const RUNNING_TEXT: u32 = 0x23468F;
pub const WRITE: u32 = 0x2F5FC4;
pub const SUCCESS: u32 = 0x2F7D4F;
pub const SUCCESS_BG: u32 = 0xE3F1E8;
pub const SUCCESS_TEXT: u32 = 0x1F5A37;
pub const DANGER: u32 = 0x9A2C20;
pub const DANGER_BG: u32 = 0xFBECEA;
pub const DANGER_BORDER: u32 = 0xE0B4AE;
pub const READ: u32 = 0xC9CDD5;
pub const ACCENT_TEXT_ON_SOFT: u32 = 0x5A3A00;
pub const DIFF_ADD_BG: u32 = 0xE9F4EC;
pub const DIFF_ADD_FG: u32 = SUCCESS_TEXT;
pub const DIFF_DEL_BG: u32 = DANGER_BG;
pub const DIFF_DEL_FG: u32 = DANGER;
/// Decision inbox: question and review icon backgrounds.
pub const KIND_QUESTION_BG: u32 = 0xE3ECFF;
pub const KIND_REVIEW_BG: u32 = 0xEDE6FF;
pub const KANBAN_DROP_BG: u32 = 0xE6E3DA;

/// Accent with the 0x33 alpha of the "accent-soft" token.
pub fn accent_soft() -> Hsla {
    let mut color = c(ACCENT);
    color.a = 0x33 as f32 / 255.0;
    color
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
