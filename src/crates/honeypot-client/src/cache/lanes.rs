//! Who reads what: a slow read never holds the others back.

use super::project_sheet::SheetKey;
use super::results::ResultsKey;
use super::*;

/// The values a fetch thread takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lane {
    /// Only the conversations on screen.
    Talks,
    /// Files and Git: the service starts programs for them.
    Files,
    /// Everything but the files, the conversations too.
    Rest,
}

/// One thread each.
pub(super) const ALL: [Lane; 7] = [
    Lane::Rest,
    Lane::Rest,
    Lane::Rest,
    Lane::Rest,
    Lane::Talks,
    Lane::Files,
    Lane::Files,
];

impl Lane {
    pub(super) fn of(key: &Key) -> Self {
        match key {
            Key::Recent(..) => Self::Talks,
            Key::Places(_)
            | Key::Folder(..)
            | Key::FoundFiles(..)
            | Key::File(..)
            | Key::FileDiff(..)
            | Key::Diff(_)
            | Key::Review(_)
            | Key::Code(_)
            | Key::CodeHere(_)
            | Key::Origins
            | Key::Results(ResultsKey::Orphans(..))
            | Key::Sheet(SheetKey::Overview(_) | SheetKey::Pulls(_)) => Self::Files,
            _ => Self::Rest,
        }
    }

    pub(super) fn takes(self, key: &Key) -> bool {
        match self {
            Self::Rest => Self::of(key) != Self::Files,
            lane => Self::of(key) == lane,
        }
    }
}
