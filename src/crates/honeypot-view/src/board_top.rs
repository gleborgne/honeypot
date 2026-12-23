//! The top of the Board: the buttons of the first row of cards stay in the window. The digest
//! starts folded when its text would push them out, and a low window has smaller gaps. Heights
//! in logical pixels.

/// Below this window height the parts of the page come closer.
const LOW_WINDOW: f32 = 640.;

/// The gap between the parts of the page, and above the first one.
pub fn page_gap(window_height: f32) -> f32 {
    if window_height < LOW_WINDOW { 16. } else { 28. }
}

/// The room kept under the buttons of the first row.
const MARGIN: f32 = 8.;

/// The top of the Board, measured with the page scrolled to its start.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FirstRow {
    /// The height the page shows: header, banners and drawer taken off.
    pub room: f32,
    /// Where the buttons of the first row end while the digest is folded. `None`: no card waits
    /// for the human.
    pub actions_end: Option<f32>,
    /// What the text of the digest adds once open.
    pub digest: f32,
}

impl FirstRow {
    /// Open, the digest would hide a button of the first row.
    pub fn hidden_by_digest(self) -> bool {
        self.actions_end
            .is_some_and(|end| end + self.digest + MARGIN > self.room)
    }
}

/// How the digest is shown now. `choice`: what the human asked for this digest, which wins.
/// `measured`: `None` until the page was drawn once, and it starts folded. `busy`: the pointer
/// is over the cards, so nothing may move under it.
pub fn digest_folded(
    choice: Option<bool>,
    now: Option<bool>,
    measured: Option<FirstRow>,
    busy: bool,
) -> bool {
    if let Some(choice) = choice {
        return choice;
    }
    match (now, measured) {
        (Some(now), _) if busy => now,
        (_, Some(row)) => row.hidden_by_digest(),
        (now, None) => now.unwrap_or(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIGHT: FirstRow = FirstRow {
        room: 600.,
        actions_end: Some(420.),
        digest: 200.,
    };
    const LARGE: FirstRow = FirstRow {
        room: 900.,
        ..TIGHT
    };

    #[test]
    fn a_digest_that_would_hide_a_button_of_the_first_row_starts_folded() {
        assert!(digest_folded(None, None, Some(TIGHT), false));
        assert!(!digest_folded(None, None, Some(LARGE), false));
        // Just enough room, then one pixel short.
        let exact = FirstRow {
            room: 628.,
            ..TIGHT
        };
        assert!(!exact.hidden_by_digest());
        assert!(
            FirstRow {
                room: 627.,
                ..exact
            }
            .hidden_by_digest()
        );
    }

    #[test]
    fn without_a_card_that_waits_nothing_can_be_hidden() {
        let nothing = FirstRow {
            actions_end: None,
            ..TIGHT
        };
        assert!(!digest_folded(None, None, Some(nothing), false));
    }

    #[test]
    fn what_the_human_chose_wins_even_when_it_hides_the_buttons() {
        assert!(!digest_folded(Some(false), None, Some(TIGHT), false));
        assert!(digest_folded(Some(true), None, Some(LARGE), false));
    }

    #[test]
    fn nothing_moves_under_the_pointer() {
        assert!(!digest_folded(None, Some(false), Some(TIGHT), true));
        assert!(digest_folded(None, Some(true), Some(LARGE), true));
        // The pointer left: the page settles.
        assert!(digest_folded(None, Some(false), Some(TIGHT), false));
    }

    #[test]
    fn a_low_window_has_smaller_gaps() {
        // 820 and 1050 screen pixels at 150 %, title bar taken off.
        assert!(page_gap(509.) < page_gap(663.));
    }

    #[test]
    fn before_the_first_measure_the_buttons_are_safe() {
        assert!(digest_folded(None, None, None, false));
    }
}
