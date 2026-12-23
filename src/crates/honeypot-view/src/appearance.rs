//! Which look the human chose for the app, and the theme it gives.

use serde::{Deserialize, Serialize};

use crate::theme::Theme;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    /// Light or dark, as the system is.
    #[default]
    System,
    Light,
    Dark,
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

    pub fn theme(&self, system_is_dark: bool) -> Theme {
        let dark = match self {
            Self::System => system_is_dark,
            Self::Light => false,
            Self::Dark => true,
        };
        if dark { Theme::dark() } else { Theme::light() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_system_choice_follows_the_system() {
        for system_is_dark in [false, true] {
            assert_eq!(
                Appearance::System.theme(system_is_dark).dark,
                system_is_dark
            );
            assert!(!Appearance::Light.theme(system_is_dark).dark);
            assert!(Appearance::Dark.theme(system_is_dark).dark);
        }
    }
}
