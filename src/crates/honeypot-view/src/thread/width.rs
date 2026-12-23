//! How wide a conversation is, on a large window: long lines are tiring to read.

use honeypot_i18n::tr;
use serde::{Deserialize, Serialize};

/// The width the human chose for the conversations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingWidth {
    Narrow,
    #[default]
    Normal,
    Wide,
    /// All the room there is.
    Full,
}

impl ReadingWidth {
    pub const ALL: [Self; 4] = [Self::Narrow, Self::Normal, Self::Wide, Self::Full];

    /// Widest column, in logical pixels, margins included.
    pub fn column(self) -> f32 {
        match self {
            Self::Narrow => 660.,
            Self::Normal => 796.,
            Self::Wide => 1100.,
            // Wider than any screen.
            Self::Full => 20_000.,
        }
    }

    pub fn name(self) -> String {
        tr(match self {
            Self::Narrow => "ui.talk.width.narrow",
            Self::Normal => "ui.talk.width.normal",
            Self::Wide => "ui.talk.width.wide",
            Self::Full => "ui.talk.width.full",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_is_wider_than_the_one_before() {
        let widths = ReadingWidth::ALL.map(ReadingWidth::column);
        assert!(widths.is_sorted_by(|a, b| a < b));
    }
}
