//! Design tokens taken from docs/design/*.dc.html.

use gpui_kit::{Hsla, rgb};

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub const BG: u32 = 0xF6F5F1;
pub const SURFACE: u32 = 0xFFFFFF;
pub const SURFACE_ALT: u32 = 0xFCFBF8;
pub const COLUMN_BG: u32 = 0xEFEDE7;
pub const INK: u32 = 0x1C1B19;
pub const MUTED: u32 = 0x5F5C55;
pub const MUTED_2: u32 = 0x6A665E;
pub const BORDER: u32 = 0xE4E1D9;
pub const BORDER_STRONG: u32 = 0xD6D2C8;
pub const RUNNING: u32 = 0x3E7BFA;
pub const SUCCESS: u32 = 0x2F7D4F;
pub const ERROR: u32 = 0x9A2C20;
pub const WRITE_BLUE: u32 = 0x2F5FC4;
pub const MCP_BROWN: u32 = 0x7A4B00;
pub const DIFF_ADD_BG: u32 = 0xE9F4EC;
pub const DIFF_ADD_FG: u32 = 0x1F5A37;
pub const DIFF_DEL_BG: u32 = 0xFBECEA;
pub const DIFF_DEL_FG: u32 = 0x9A2C20;

/// Monospace font. IBM Plex Mono is not bundled in the prototype: fall back to a Windows font.
pub const MONO: &str = "Cascadia Mono";
/// UI font. IBM Plex Sans is not bundled in the prototype: fall back to a Windows font.
pub const SANS: &str = "Segoe UI";
