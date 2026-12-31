//! The logo of each site of tickets. The SVGs in `assets/site/` are drawn after the logos of the
//! brands, which own them.

use gpui_kit::*;
use honeypot_core::TicketSite;

use crate::theme::{self, c};

const GITHUB: &[u8] = include_bytes!("../assets/site/github.svg");
const AZURE: &[u8] = include_bytes!("../assets/site/azure-devops.svg");

const GITHUB_PATH: &str = "site/github.svg";
const AZURE_PATH: &str = "site/azure-devops.svg";

/// For [`crate::components::AppAssets`].
pub(crate) fn asset(path: &str) -> Option<&'static [u8]> {
    match path {
        GITHUB_PATH => Some(GITHUB),
        AZURE_PATH => Some(AZURE),
        _ => None,
    }
}

/// The logo of `site`, `size` pixels wide, in the color of the text.
pub fn site_logo(site: TicketSite, size: f32) -> Svg {
    let path = match site {
        TicketSite::Github => GITHUB_PATH,
        TicketSite::AzureDevops => AZURE_PATH,
    };
    svg()
        .path(path)
        .flex_none()
        .size(px(size))
        .text_color(c(theme::TEXT))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{AssetSource, SvgRenderer};

    use super::{AZURE_PATH, GITHUB_PATH};
    use crate::components::AppAssets;

    #[test]
    fn every_logo_is_embedded_and_draws_something() {
        let renderer = SvgRenderer::new(Arc::new(AppAssets));
        for path in [GITHUB_PATH, AZURE_PATH] {
            let bytes = AppAssets.load(path).expect("loads").expect(path);
            let image = renderer.render_single_frame(&bytes, 1.0).expect("reads");
            let drawn = image.as_bytes(0).expect("a frame");
            assert!(drawn.chunks(4).any(|pixel| pixel[3] == 255), "{path}");
        }
    }
}
