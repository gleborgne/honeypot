//! Mermaid diagrams drawn as pictures: the `merman` crate reads, lays out and paints them, with no
//! browser and no JavaScript. Texts are measured and painted with the same font, so they fit in
//! their boxes.
//!
//! The font files come from the Windows folder; elsewhere the built-in measures of merman are
//! used, and a long label may be cut.

use std::path::PathBuf;
use std::sync::OnceLock;

use merman::svg::export::{NativeFontContext, NativeFontOptions, RasterFitBox, RasterOptions};
use merman::{
    Engine, MermaidConfig, OperationControl, ParseOptions, PngRequest, RenderOutput, RenderRequest,
    Renderer, SvgEnvironment, SvgRequest,
};
use serde_json::json;

const FONT: &str = "Segoe UI";
/// Pixels of the picture for one of the diagram: sharp on a dense screen.
const SCALE: f32 = 2.0;
/// Largest side of a picture, in pixels.
const LARGEST: u32 = 4096;

/// A drawn diagram.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub png: Vec<u8>,
    /// Its own size on screen; the picture has more pixels.
    pub width: f32,
    pub height: f32,
}

/// Loaded once; `None` when they cannot be read.
fn fonts() -> Option<&'static NativeFontContext> {
    static FONTS: OnceLock<Option<NativeFontContext>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let windows = PathBuf::from(std::env::var_os("WINDIR")?);
            let mut options = NativeFontOptions::default();
            for file in ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf"] {
                let path = windows.join("Fonts").join(file);
                if path.exists() {
                    options = options.with_font_file(path);
                }
            }
            options.load(&OperationControl::new()).ok()
        })
        .as_ref()
}

fn renderer(dark: bool) -> Renderer {
    let config = MermaidConfig::from_value(json!({
        "theme": if dark { "dark" } else { "default" },
        "fontFamily": FONT,
        "themeVariables": { "fontFamily": FONT },
    }));
    Renderer::new()
        .with_engine(Engine::new().with_site_config(config))
        .with_parse_options(ParseOptions::strict())
}

/// What a diagram is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Paper {
    /// `0xRRGGBB`.
    pub color: u32,
    /// Asks for light lines and texts.
    pub dark: bool,
}

/// Draws a diagram, or says why it cannot (one line, in English). It
/// takes a while: never on the thread of the windows.
pub fn draw(source: &str, paper: Paper) -> Result<Picture, String> {
    let mut svg = SvgRequest::default();
    if let Some(fonts) = fonts()
        && let Ok(environment) =
            SvgEnvironment::deterministic().with_native_font_context(fonts.clone())
    {
        svg.environment = environment;
    }
    let options = RasterOptions::default()
        .with_fit_to(RasterFitBox::contain(LARGEST, LARGEST))
        .with_scale(SCALE)
        .with_background(format!("#{:06X}", paper.color));
    let request = RenderRequest::png(source, OperationControl::new(), PngRequest { svg, options });
    let output = renderer(paper.dark).render(request).map_err(|error| {
        let error = error.to_string();
        error.lines().next().unwrap_or_default().to_owned()
    })?;
    let RenderOutput::Png(Some(png)) = output else {
        return Err("No Mermaid diagram detected".into());
    };
    let (width, height) = png_size(&png.bytes).ok_or("Not a picture")?;
    Ok(Picture {
        png: png.bytes,
        width: width as f32 / SCALE,
        height: height as f32 / SCALE,
    })
}

/// The size of a PNG in pixels, from its header.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    (png.get(1..4)? == b"PNG").then_some((side(16)?, side(20)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Paper = Paper {
        color: 0xFFFFFF,
        dark: false,
    };
    const NIGHT: Paper = Paper {
        color: 0x201F1C,
        dark: true,
    };

    #[test]
    fn the_usual_diagrams_draw() {
        for source in [
            "flowchart LR\n  a[Début] --> b{Prêt ?}\n  b -->|oui| c[(Base)]",
            "sequenceDiagram\n  Humain->>Agent: Corrige\n  Agent-->>Humain: Fait",
            "classDiagram\n  class Task {\n    +String title\n  }\n  Task --> Run",
            "stateDiagram-v2\n  [*] --> Active\n  Active --> [*]",
            "erDiagram\n  TASK ||--o{ RUN : has",
            "gantt\n  title Lots\n  section A\n  Lot 1 :a1, 2026-01-01, 3d",
            "pie\n  \"fait\" : 3\n  \"reste\" : 2",
        ] {
            for paper in [WHITE, NIGHT] {
                let picture = draw(source, paper).unwrap_or_else(|e| panic!("{source}: {e}"));
                assert!(picture.width > 40. && picture.height > 40., "{source}");
            }
        }
    }

    #[test]
    fn a_broken_diagram_says_why() {
        for source in ["", "not a diagram", "flowchart TD\n  A[Open --> B\n  B -->"] {
            let why = draw(source, WHITE).unwrap_err();
            assert!(!why.is_empty() && !why.contains('\n'), "{source}: {why}");
        }
        assert_eq!(png_size(b"not a png"), None);
    }
}
