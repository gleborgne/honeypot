//! The words of a screen whose service no longer answers: it keeps the last state, and says from
//! when it is. Nothing is hidden, and no answer waits to be sent.

use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use super::scene::at_words;

/// The last state the service sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownState {
    /// When it came: also the `now` of the [`super::Scene`], so that the ages stop with it.
    pub at: Timestamp,
}

impl KnownState {
    /// "HoneyPot no longer answers. You see the last known state, at 10:41."
    pub fn band(&self, now: Timestamp) -> String {
        trf("ui.glance.cut.band", &[("when", at_words(self.at, now))])
    }

    /// The hour in place of the age of a card: "at 10:41".
    pub fn hour(&self, now: Timestamp) -> String {
        at_words(self.at, now)
    }

    /// In place of what an agent does: "At work at 10:41".
    pub fn working(&self, now: Timestamp) -> String {
        trf("ui.glance.cut.working", &[("when", at_words(self.at, now))])
    }

    /// What it means, under the band.
    pub fn hint() -> String {
        tr("ui.glance.cut.hint")
    }

    /// In one line, for the phone.
    pub fn short() -> String {
        tr("ui.glance.cut.short")
    }

    /// Why the buttons that write do nothing.
    pub fn refused() -> String {
        tr("ui.glance.cut.refused")
    }
}
