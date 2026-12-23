//! Which look the human chose for the app, and the theme it gives.

use serde::{Deserialize, Serialize};

use crate::theme::Theme;
use crate::theme_library::ThemeLibrary;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    /// Light or dark, as the system is.
    #[default]
    System,
    Light,
    Dark,
    /// A theme of the library, by the name of its file.
    Imported(String),
}

impl Appearance {
    /// Those that come with the app, in the order they are offered.
    pub const OWN: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The name of `--theme` on the command line.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "system" => Self::System,
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => return None,
        })
    }

    /// `None`: an imported theme that is gone or broken.
    pub fn theme(&self, system_is_dark: bool, library: &ThemeLibrary) -> Option<Theme> {
        let dark = match self {
            Self::System => system_is_dark,
            Self::Light => false,
            Self::Dark => true,
            Self::Imported(id) => return library.theme(id),
        };
        Some(if dark { Theme::dark() } else { Theme::light() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_system_choice_follows_the_system() {
        let library = ThemeLibrary::new("nowhere".into());
        for system in [false, true] {
            let dark = |choice: Appearance| choice.theme(system, &library).map(|t| t.dark);
            assert_eq!(dark(Appearance::System), Some(system));
            assert_eq!(dark(Appearance::Light), Some(false));
            assert_eq!(dark(Appearance::Dark), Some(true));
            assert_eq!(dark(Appearance::Imported("gone".into())), None);
        }
    }

    #[test]
    fn a_choice_is_kept_as_a_word() {
        let kept = |choice| serde_json::to_string(&choice).unwrap();
        assert_eq!(kept(Appearance::System), r#""system""#);
        let ocean = kept(Appearance::Imported("theme-ocean".into()));
        assert_eq!(ocean, r#"{"imported":"theme-ocean"}"#);
    }
}
