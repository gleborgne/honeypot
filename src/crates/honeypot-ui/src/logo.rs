//! The HoneyPot logo, embedded in the binary. The PNGs in `assets/logo/` are rendered from
//! `docs/honeypot-logo.svg` (64 px and up) and `docs/honeypot-logo-simple.svg` (the
//! `honeypot-simple-*` files, readable at small sizes). Transparent background.

use std::sync::{Arc, OnceLock};

use gpui_kit::{Image, ImageFormat};

/// 32 px simple logo: the tray icon.
pub const PNG_32: &[u8] = include_bytes!("../assets/logo/honeypot-simple-32.png");

/// 64 px simple logo: drawn at 24 px in the header, sharp on high-DPI screens.
const PNG_64: &[u8] = include_bytes!("../assets/logo/honeypot-simple-64.png");

/// The header logo, decoded once and shared by every window.
pub fn header_logo() -> Arc<Image> {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    LOGO.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, PNG_64.to_vec())))
        .clone()
}

/// The detailed bee of `docs/honeypot-logo.svg`, for the large sizes of the first-launch guide.
/// Drawn at 400 px (GPUI doubles the size it is written with).
pub fn large_logo() -> Arc<Image> {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    LOGO.get_or_init(|| {
        let svg = include_str!("../assets/logo/honeypot-large.svg");
        Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()))
    })
    .clone()
}
