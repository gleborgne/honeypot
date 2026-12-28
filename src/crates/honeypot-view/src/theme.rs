//! A visual theme: the colors, fonts, text sizes, corners and shadows of the whole app. One is
//! active at a time; the screens name roles and ask it for the values.

use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use crate::palette::{self, Color};

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Light text on dark surfaces.
    pub dark: bool,
    colors: [u32; palette::COUNT],
    pub fonts: Fonts,
    pub text_sizes: TextSizes,
    pub radii: Radii,
    pub shadows: Shadows,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fonts {
    pub sans: String,
    /// Of the titles.
    pub display: String,
    pub mono: String,
}

/// In pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSizes {
    pub tiny: f32,
    pub meta: f32,
    pub log: f32,
    pub secondary: f32,
    pub body: f32,
    /// What is read at length: conversations, documents.
    pub lead: f32,
    /// Title of a card or of a group.
    pub heading: f32,
    /// Title of a dialog or of a section.
    pub title: f32,
    /// Name of the thing a page is about.
    pub headline: f32,
    pub page_title: f32,
}

/// In pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Radii {
    /// Checkboxes, chips in a line, the sharp corner of a bubble.
    pub tiny: f32,
    pub small: f32,
    pub card: f32,
    pub menu: f32,
    pub section: f32,
}

/// How dark the shadows are, from 0 (none) to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Shadows {
    /// Under what floats: menus, dialogs, notices.
    pub floating: f32,
    /// Under the small raised parts of a control.
    pub raised: f32,
    /// The veil behind a dialog.
    pub scrim: f32,
}

impl Theme {
    pub fn light() -> Self {
        Self {
            dark: false,
            colors: palette::LIGHT,
            fonts: Fonts {
                sans: "Funnel Sans".into(),
                display: "Funnel Display".into(),
                mono: "IBM Plex Mono".into(),
            },
            text_sizes: TextSizes {
                tiny: 11.,
                meta: 12.,
                log: 12.5,
                secondary: 13.,
                body: 14.,
                lead: 15.,
                heading: 16.,
                title: 18.,
                headline: 20.,
                page_title: 26.,
            },
            radii: Radii {
                tiny: 4.,
                small: 8.,
                card: 10.,
                menu: 12.,
                section: 14.,
            },
            shadows: Shadows {
                floating: 0.1,
                raised: 0.1,
                scrim: 0.35,
            },
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            colors: palette::DARK,
            shadows: Shadows {
                floating: 0.45,
                raised: 0.3,
                scrim: 0.6,
            },
            ..Self::light()
        }
    }

    /// `0xRRGGBB`.
    pub fn color(&self, color: Color) -> u32 {
        self.colors[color.index()]
    }

    pub(crate) fn set_color(&mut self, color: Color, value: u32) {
        self.colors[color.index()] = value;
    }

    pub fn has_the_colors_of(&self, other: &Self) -> bool {
        self.colors == other.colors
    }
}

static ACTIVE: LazyLock<RwLock<Arc<Theme>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Theme::light())));

/// The theme the screens are drawn with.
pub fn active() -> Arc<Theme> {
    ACTIVE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The windows have to be drawn again afterwards.
pub fn set_active(theme: Theme) {
    *ACTIVE.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(theme);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::*;

    fn luminance(color: u32) -> f32 {
        let part = |shift: u32| {
            let v = (color >> shift & 0xFF) as f32 / 255.;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// `(text, what is behind it)`, as the screens put them together.
    fn pairs() -> Vec<(Color, Color)> {
        let mut pairs = vec![
            (SURFACE, TEXT),
            (SURFACE, PRIMARY_HOVER),
            (SURFACE, DANGER),
            (ON_ACCENT, ACCENT),
            (ON_ACCENT_MUTED, HONEY),
            (ON_GOING, GOING),
            (ON_GOING_MUTED, GOING),
            (ON_INVERSE, INVERSE),
            (INVERSE_MUTED, INVERSE),
            (ON_INVERSE, INVERSE_HOVER),
            (ON_SCRIM, SCRIM),
            (RUNNING_TEXT, RUNNING_BG),
            (RUNNING_TEXT, KIND_QUESTION_BG),
            (SUCCESS_TEXT, SUCCESS_BG),
            (DANGER, DANGER_BG),
            (KIND_REVIEW_TEXT, KIND_REVIEW_BG),
            (LINK, KIND_REVIEW_BG),
            (ACCENT_TEXT_ON_SOFT, KIND_LOOP_BG),
            (ACCENT_TEXT_ON_SOFT, YOUR_TURN_BG),
            (TEXT, YOUR_TURN_BG),
            (TEXT_STRONG_MUTED, YOUR_TURN_BG),
            (TEXT_SUBTLE, YOUR_TURN_BG),
            (DANGER, YOUR_TURN_BG),
            (TEXT, UNSAVED_BG),
            (TEXT_STRONG_MUTED, UNSAVED_BG),
            (TEXT, BUBBLE_YOU),
            (LINK, BUBBLE_YOU),
            (ON_ACCENT, HONEY),
            (ON_ACCENT, HONEY_DEEP),
            (ON_ACCENT, HONEY_END),
            (ON_ACCENT, HONEY_FULL),
            (ON_SCRIM, HONEY_READY),
            (TEXT, HONEY_PAGE),
            (TEXT_STRONG_MUTED, HONEY_PAGE),
            (TEXT_SUBTLE, HONEY_PAGE),
            (TEXT, HONEY_DROP),
            (TEXT_SUBTLE, HONEY_DROP),
        ];
        for behind in [BG, SURFACE, SURFACE_SOFT, SURFACE_MUTED, GROUP_BG] {
            let texts = [
                TEXT,
                TEXT_STRONG_MUTED,
                TEXT_SUBTLE,
                LINK,
                LINK_HOVER,
                WRITE,
                DANGER,
                SUCCESS_TEXT,
                RUNNING_TEXT,
            ];
            pairs.extend(texts.map(|text| (text, behind)));
        }
        let words = [
            CODE_KEYWORD,
            CODE_STRING,
            CODE_COMMENT,
            CODE_VALUE,
            CODE_TYPE,
            CODE_FUNCTION,
            CODE_PROPERTY,
        ];
        for behind in [SURFACE, DIFF_ADD_BG, DIFF_DEL_BG] {
            pairs.extend(words.map(|word| (word, behind)));
        }
        pairs
    }

    #[test]
    fn every_text_reads_on_what_is_behind_it() {
        let mut low = Vec::new();
        for theme in [Theme::light(), Theme::dark()] {
            for (text, behind) in pairs() {
                let found = contrast(theme.color(text), theme.color(behind));
                if found < 4.5 {
                    let which = if theme.dark { "dark" } else { "light" };
                    low.push(format!(
                        "{which}: {} on {}: {found:.2}",
                        text.name(),
                        behind.name()
                    ));
                }
            }
        }
        assert!(low.is_empty(), "less than 4.5:\n{}", low.join("\n"));
    }

    #[test]
    fn every_role_has_its_own_name() {
        let names: std::collections::HashSet<_> = Color::all().map(Color::name).collect();
        assert_eq!(names.len(), palette::COUNT);
    }
}
