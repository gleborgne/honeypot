//! How the Board fills its width: the room around the page, and how many cards go side by side in
//! each group. A card that takes an answer needs a third of a laptop; one that only tells how the
//! work goes is read across, and gets half. Widths in logical pixels.

/// What the pinned preview takes on the right of the Board.
pub const PINNED: f32 = 380.;

/// Below this width the Board has no room for a preview beside it.
const PIN_FROM: f32 = 1100.;

/// Below this window height the parts of the page come closer.
const LOW_WINDOW: f32 = 640.;

/// Below this height "For later" follows the page: kept in view, it would hide the tasks.
const PINS_DRAWER_FROM: f32 = 860.;

/// Below this width the words of the first lines give way to icons, to stay on one line each.
const TIGHT_PAGE: f32 = 1250.;

/// The space on each side of the page.
pub const PAGE_SIDE: f32 = 28.;

/// Above the first part of the page.
pub fn page_top(window_height: f32) -> f32 {
    if window_height < LOW_WINDOW { 16. } else { 26. }
}

/// Between two parts of the page.
pub fn page_gap(window_height: f32) -> f32 {
    if window_height < LOW_WINDOW { 12. } else { 18. }
}

/// Does "For later" stay at the bottom of the window, whatever is scrolled?
pub fn pins_drawer(window_height: f32) -> bool {
    window_height >= PINS_DRAWER_FROM
}

pub fn is_tight(page: f32) -> bool {
    page < TIGHT_PAGE
}

pub fn can_pin(window: f32) -> bool {
    window >= PIN_FROM
}

/// The width left to the page; `pinned`: a preview is on the right.
pub fn page_width(window: f32, pinned: bool) -> f32 {
    if pinned && can_pin(window) {
        window - PINNED
    } else {
        window
    }
}

/// The cards that wait for an answer, side by side in a page this wide.
pub fn asked_columns(page: f32) -> u16 {
    match page {
        w if w >= 2300. => 4,
        w if w >= 1100. => 3,
        _ => 2,
    }
}

/// The cards that wait for an answer: how many columns, and how many rows the first one takes. It
/// is the one to answer first: larger than the others, which stand beside it.
pub fn asked_grid(page: f32, count: usize) -> (u16, u16) {
    let fit = asked_columns(page);
    let others = u16::try_from(count.saturating_sub(1)).unwrap_or(u16::MAX);
    // Two small cards at least are as high as the large one.
    let columns = (1 + others.div_ceil(2)).clamp(2, fit);
    let highest = if columns == 2 { 2 } else { 3 };
    let rows = others.div_ceil(columns - 1).clamp(1, highest);
    (columns, rows)
}

/// The tasks that go on without the human.
pub fn moving_columns(page: f32) -> u16 {
    match page {
        w if w >= 3000. => 5,
        w if w >= 1700. => 4,
        w if w >= 1100. => 2,
        _ => 1,
    }
}

/// The tasks that only need a line or two: waiting, finished, closed, kept for later.
pub fn small_columns(page: f32) -> u16 {
    match page {
        w if w >= 1600. => 4,
        w if w >= 1100. => 3,
        _ => 2,
    }
}

/// `fit` columns for `count` cards: a row not full gives its room to its cards, up to half of the
/// width each.
pub fn filled(fit: u16, count: usize) -> u16 {
    let count = u16::try_from(count).unwrap_or(u16::MAX);
    count.clamp(fit.min(2), fit)
}

/// The two ways to order "your turn" are written out, not behind one icon.
pub fn shows_order(page: f32) -> bool {
    page >= PIN_FROM
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wider_window_has_more_columns() {
        let widths = [1000., 1440., 1920., 2560., 3413.];
        assert_eq!(widths.map(asked_columns), [2, 3, 3, 4, 4]);
        assert_eq!(widths.map(moving_columns), [1, 2, 4, 4, 5]);
        assert_eq!(widths.map(small_columns), [2, 3, 4, 4, 4]);
    }

    #[test]
    fn the_columns_follow_what_a_pinned_preview_leaves() {
        let page = page_width(1440., true);
        assert_eq!(page, 1060.);
        assert_eq!((asked_columns(page), moving_columns(page)), (2, 1));
        assert!(!shows_order(page));
        assert_eq!(moving_columns(page_width(1920., true)), 2);
        // Too narrow: nothing is pinned, the page keeps its width.
        assert!(!can_pin(1000.));
        assert_eq!(page_width(1000., true), 1000.);
    }

    #[test]
    fn a_row_not_full_gives_its_room_to_its_cards() {
        assert_eq!([1, 2, 3, 9].map(|n| filled(4, n)), [2, 2, 3, 4]);
        assert_eq!([1, 9].map(|n| filled(1, n)), [1, 1]);
    }

    #[test]
    fn the_first_card_takes_the_height_of_the_ones_beside_it() {
        let grid = |page: f32| [1, 2, 3, 4, 7, 12].map(|count| asked_grid(page, count));
        assert_eq!(
            grid(1900.),
            [(2, 1), (2, 1), (2, 2), (3, 2), (3, 3), (3, 3)]
        );
        assert_eq!(
            grid(1000.),
            [(2, 1), (2, 1), (2, 2), (2, 2), (2, 2), (2, 2)]
        );
    }

    #[test]
    fn a_low_window_has_smaller_gaps() {
        assert!(page_gap(509.) < page_gap(663.));
        assert!(page_top(509.) < page_top(663.));
    }

    #[test]
    fn for_later_leaves_a_low_window_to_the_tasks() {
        assert_eq!([663., 800., 1000.].map(pins_drawer), [false, false, true]);
    }
}
