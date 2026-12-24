//! The logo of each harness, so that a harness is known without its name. The SVGs in
//! `assets/harness/` are drawn for HoneyPot after the logos of the brands, which own them.

use std::sync::{Arc, OnceLock};

use gpui_kit::*;
use honeypot_core::HarnessKind;

use crate::components::{AppIcon, icon};
use crate::theme::{self, c};

const CLAUDE: &[u8] = include_bytes!("../assets/harness/claude.svg");
const CODEX: &[u8] = include_bytes!("../assets/harness/codex.svg");
const ANTIGRAVITY: &[u8] = include_bytes!("../assets/harness/antigravity.svg");

const CLAUDE_PATH: &str = "harness/claude.svg";
const CODEX_PATH: &str = "harness/codex.svg";

const CLAUDE_COLOR: u32 = 0xd97757;

/// The logos in one color, for [`crate::components::AppAssets`].
pub(crate) fn asset(path: &str) -> Option<&'static [u8]> {
    match path {
        CLAUDE_PATH => Some(CLAUDE),
        CODEX_PATH => Some(CODEX),
        _ => None,
    }
}

/// The logo of `harness`, `size` pixels wide. A harness without a logo gets the icon of an agent.
pub fn harness_logo(harness: HarnessKind, size: f32) -> AnyElement {
    let one_color = |path: &'static str, color: Hsla| {
        svg()
            .path(path)
            .flex_none()
            .size(px(size))
            .text_color(color)
            .into_any_element()
    };
    match harness {
        HarnessKind::Claude => one_color(CLAUDE_PATH, rgb(CLAUDE_COLOR).into()),
        HarnessKind::Codex => one_color(CODEX_PATH, c(theme::TEXT)),
        // `svg` draws in one color: this one is a picture.
        HarnessKind::Antigravity => img(antigravity())
            .flex_none()
            .size(px(size))
            .into_any_element(),
        _ => icon(AppIcon::Agent, size).into_any_element(),
    }
}

/// Decoded once and shared by every window.
fn antigravity() -> Arc<Image> {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    LOGO.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Svg, ANTIGRAVITY.to_vec())))
        .clone()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{AssetSource, SvgRenderer};

    use super::{ANTIGRAVITY, CLAUDE, CLAUDE_PATH, CODEX, CODEX_PATH};
    use crate::components::AppAssets;

    #[test]
    fn the_logos_in_one_color_are_embedded() {
        for path in [CLAUDE_PATH, CODEX_PATH] {
            assert!(AppAssets.load(path).expect("loads").is_some(), "{path}");
        }
    }

    /// A logo that cannot be read would leave a hole, without a word.
    #[test]
    fn every_logo_draws_something() {
        let renderer = SvgRenderer::new(Arc::new(AppAssets));
        for bytes in [CLAUDE, CODEX, ANTIGRAVITY] {
            let image = renderer.render_single_frame(bytes, 1.0).expect("reads");
            let drawn = image.as_bytes(0).expect("a frame");
            assert!(drawn.chunks(4).any(|pixel| pixel[3] == 255));
        }
    }
}
