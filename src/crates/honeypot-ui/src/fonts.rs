//! Bundled fonts, SIL OFL 1.1: Funnel Sans (400/500/600/700) for the texts, Funnel Display
//! (600/700) for the titles, IBM Plex Mono (400/500). IBM Plex Sans stays for the themes exported
//! while it was the font of the app. The license texts, `assets/fonts/OFL*.txt`, stay next to them.

use std::borrow::Cow;

use gpui_kit::App;

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/FunnelSans-Regular.ttf"),
    include_bytes!("../assets/fonts/FunnelSans-Medium.ttf"),
    include_bytes!("../assets/fonts/FunnelSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/FunnelSans-Bold.ttf"),
    include_bytes!("../assets/fonts/FunnelDisplay-SemiBold.ttf"),
    include_bytes!("../assets/fonts/FunnelDisplay-Bold.ttf"),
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
