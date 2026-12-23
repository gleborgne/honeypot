//! The colours of the characters. A program asks for "yellow" or for any RGB colour, most often
//! with a dark window in mind: here each text stays readable on what is behind it.

use alacritty_terminal::vte::ansi::{Color, NamedColor};

/// The colours of the window, as `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub text: u32,
    pub background: u32,
    pub selection: u32,
    /// Behind the matches of a search, and behind the one shown.
    pub found: u32,
    pub found_here: u32,
    /// Black, red, green, yellow, blue, magenta, cyan, white; then the same, bright.
    pub ansi: [u32; 16],
}

/// Least contrast between a text and its background (WCAG AA).
const CONTRAST: f32 = 4.5;

impl Palette {
    /// The colour `index` of a program: 0 to 255, then the text, the background and the others.
    pub(crate) fn at(&self, index: usize) -> u32 {
        const BACKGROUND: usize = NamedColor::Background as usize;
        const DIM_FIRST: usize = NamedColor::DimBlack as usize;
        const DIM_LAST: usize = NamedColor::DimWhite as usize;
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let level = |step: usize| if step == 0 { 0 } else { 55 + 40 * step as u32 };
                let cube = index - 16;
                level(cube / 36) << 16 | level(cube / 6 % 6) << 8 | level(cube % 6)
            }
            232..=255 => (8 + 10 * (index as u32 - 232)) * 0x01_0101,
            BACKGROUND => self.background,
            DIM_FIRST..=DIM_LAST => self.ansi[index - DIM_FIRST],
            _ => self.text,
        }
    }

    pub(crate) fn of(&self, color: Color) -> u32 {
        match color {
            Color::Named(name) => self.at(name as usize),
            Color::Indexed(index) => self.at(index.into()),
            Color::Spec(rgb) => u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]),
        }
    }
}

fn channels(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (color >> shift & 0xFF) as f32)
}

/// `color`, a part of the way (0 to 1) to `to`.
pub(crate) fn mix(color: u32, to: u32, part: f32) -> u32 {
    let (from, to) = (channels(color), channels(to));
    (0..3).fold(0, |mixed, i| {
        mixed << 8 | (from[i] + (to[i] - from[i]) * part).round() as u32
    })
}

fn luminance(color: u32) -> f32 {
    let [r, g, b] = channels(color).map(|v| {
        let v = v / 255.;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `text`, made darker or lighter until it reads on `background`.
pub(crate) fn readable(text: u32, background: u32) -> u32 {
    if contrast(text, background) >= CONTRAST {
        return text;
    }
    let end = if contrast(0, background) >= contrast(0xFF_FFFF, background) {
        0
    } else {
        0xFF_FFFF
    };
    (1..=10)
        .map(|step| mix(text, end, step as f32 / 10.))
        .find(|color| contrast(*color, background) >= CONTRAST)
        .unwrap_or(end)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const LIGHT: Palette = Palette {
        text: 0x1C1B19,
        background: 0xFFFFFF,
        selection: 0xDCE8FF,
        found: 0xFDF1DB,
        found_here: 0xE9A422,
        ansi: [
            0x1C1B19, 0x9A2C20, 0x1F5A37, 0x7A4B00, 0x2F5FC4, 0x6B3FA0, 0x0B5F6E, 0xE4E1D9,
            0x6A665E, 0x9A2C20, 0x2F7D4F, 0x7A4B00, 0x3E7BFA, 0x6B3FA0, 0x0B5F6E, 0xFFFFFF,
        ],
    };

    #[test]
    fn every_text_reads_on_every_background() {
        for background in [0xFFFFFF, 0x1C1B19, 0xDCE8FF, 0x9A2C20, 0x808080, 0xFFFF00] {
            for index in 0..256 {
                let text = readable(LIGHT.at(index), background);
                assert!(
                    contrast(text, background) >= CONTRAST,
                    "{index} on {background:06X}: {text:06X}"
                );
            }
        }
    }

    #[test]
    fn a_readable_colour_does_not_change() {
        assert_eq!(readable(0x9A2C20, 0xFFFFFF), 0x9A2C20);
        // The white of a dark window, on white.
        assert_ne!(readable(0xFFFFFF, 0xFFFFFF), 0xFFFFFF);
    }

    #[test]
    fn the_256_colours_are_the_usual_ones() {
        assert_eq!(LIGHT.at(16), 0x000000);
        assert_eq!(LIGHT.at(196), 0xFF0000);
        assert_eq!(LIGHT.at(231), 0xFFFFFF);
        assert_eq!(LIGHT.at(232), 0x080808);
        assert_eq!(LIGHT.at(255), 0xEEEEEE);
    }

    #[test]
    fn mixing_stays_between_the_two() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.), 0x000000);
        assert_eq!(mix(0x000000, 0xFFFFFF, 1.), 0xFFFFFF);
        assert_eq!(mix(0x102030, 0x302010, 0.5), 0x202020);
    }
}
