//! Bundled fonts: IBM Plex Sans (400/500/600/700) and IBM Plex Mono (400/500), SIL OFL 1.1.
//! The license text is `assets/fonts/OFL.txt`; keep it next to the fonts.

use std::borrow::Cow;

use gpui_kit::App;

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
];

/// Registers the fonts in GPUI's text system. Call once at startup, before opening a window.
pub fn register(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("honeypot-desktop: cannot register the bundled fonts: {error}");
    }
}
