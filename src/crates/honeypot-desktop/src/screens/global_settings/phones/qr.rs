//! The QR code of an address, drawn square by square: no picture service sees the address.

use gpui_kit::*;
use qrcode::{Color, EcLevel, QrCode};

use honeypot_ui::theme::{self, c};

/// Side the code is drawn in, at most.
const SIDE: f32 = 232.;
/// Empty modules around the code, which a camera needs to find it.
const QUIET: usize = 3;

/// The modules of a code: its width, then row by row whether each one is inked.
pub(super) fn modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = QrCode::with_error_correction_level(text, EcLevel::M).ok()?;
    let inked = code.to_colors().iter().map(|c| *c == Color::Dark).collect();
    Some((code.width(), inked))
}

/// Dark on light whatever the theme: many cameras do not read the reverse.
pub(super) fn picture(text: &str, label: SharedString) -> Option<Stateful<Div>> {
    let (width, inked) = modules(text)?;
    let dark_theme = honeypot_view::theme::active().dark;
    let (paper, ink) = if dark_theme {
        (theme::TEXT, theme::SURFACE)
    } else {
        (theme::SURFACE, theme::TEXT)
    };
    let around = width + 2 * QUIET;
    // Whole pixels, so no seam shows between two modules.
    let module = (SIDE / around as f32).floor().max(2.);
    let side = module * around as f32;
    let paint = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for (at, _) in inked.iter().enumerate().filter(|(_, on)| **on) {
                let x = (at % width + QUIET) as f32 * module;
                let y = (at / width + QUIET) as f32 * module;
                let square = Bounds::new(
                    point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                    size(px(module), px(module)),
                );
                window.paint_quad(fill(square, c(ink)));
            }
        },
    )
    .size_full();
    Some(
        div()
            .id("phones-qr")
            .role(Role::Image)
            .aria_label(label)
            .flex_none()
            .size(px(side))
            .bg(c(paper))
            .rounded(theme::radius_small())
            .child(paint),
    )
}

#[cfg(test)]
mod tests {
    // Not `super::*`: `gpui_kit::*` brings a `test` attribute of its own.
    use super::modules;

    #[test]
    fn an_address_makes_a_square_with_its_corner_marks() {
        let (width, inked) = modules("https://mon-pc.exemple.ts.net:7443").unwrap();
        assert_eq!(inked.len(), width * width);
        // The finder pattern of the top left corner: a full row of seven, then a blank.
        assert!(inked[..7].iter().all(|on| *on));
        assert!(!inked[7]);
    }
}
