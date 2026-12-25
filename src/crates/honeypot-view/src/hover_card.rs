//! When a card that opens beside an item under the pointer shows and goes away. The card holds
//! buttons: it stays while the pointer goes to it, and while the pointer is on it.

/// What the pointer is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// The item of the list.
    Item,
    /// The card beside it.
    Card,
}

/// What to do with the timer after the pointer moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timer {
    /// Let it run.
    Keep,
    Stop,
    /// Start it again, then call [`HoverCard::open`].
    Open,
    /// Start it again, then call [`HoverCard::hide`].
    Close,
}

/// The card of one list: one shows at a time.
#[derive(Debug)]
pub struct HoverCard<K> {
    shown: Option<K>,
    over: Option<(K, Spot)>,
}

impl<K> Default for HoverCard<K> {
    fn default() -> Self {
        Self {
            shown: None,
            over: None,
        }
    }
}

impl<K: PartialEq> HoverCard<K> {
    pub fn shown(&self) -> Option<&K> {
        self.shown.as_ref()
    }

    pub fn shows(&self, key: &K) -> bool {
        self.shown.as_ref() == Some(key)
    }

    pub fn enter(&mut self, key: K, spot: Spot) -> Timer {
        let stays = spot == Spot::Card || self.shows(&key);
        self.over = Some((key, spot));
        if stays { Timer::Stop } else { Timer::Open }
    }

    /// The pointer may enter the next place before it is said to leave the last one: leaving a
    /// place it is no longer on changes nothing.
    pub fn leave(&mut self, key: &K, spot: Spot) -> Timer {
        if !matches!(&self.over, Some((k, s)) if k == key && *s == spot) {
            return Timer::Keep;
        }
        self.over = None;
        if self.shown.is_some() {
            Timer::Close
        } else {
            Timer::Stop
        }
    }

    /// The pointer rested long enough on the item.
    pub fn open(&mut self, key: K) {
        self.shown = Some(key);
    }

    /// Returns whether a card was shown. It opens again only once the pointer left and came back.
    pub fn hide(&mut self) -> bool {
        self.shown.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(key: &'static str) -> HoverCard<&'static str> {
        let mut card = HoverCard::default();
        assert_eq!(card.enter(key, Spot::Item), Timer::Open);
        card.open(key);
        card
    }

    #[test]
    fn the_card_stays_while_the_pointer_goes_to_it() {
        // Across the gap between the two.
        let mut card = shown("a");
        assert_eq!(card.leave(&"a", Spot::Item), Timer::Close);
        assert_eq!(card.enter("a", Spot::Card), Timer::Stop);
        assert!(card.shows(&"a"));
        // The card says "entered" before the item says "left".
        let mut card = shown("a");
        assert_eq!(card.enter("a", Spot::Card), Timer::Stop);
        assert_eq!(card.leave(&"a", Spot::Item), Timer::Keep);
        // Back to the item, then away.
        assert_eq!(card.enter("a", Spot::Item), Timer::Stop);
        assert_eq!(card.leave(&"a", Spot::Card), Timer::Keep);
        assert_eq!(card.leave(&"a", Spot::Item), Timer::Close);
    }

    #[test]
    fn another_item_takes_the_card() {
        let mut card = shown("a");
        assert_eq!(card.enter("b", Spot::Item), Timer::Open);
        assert_eq!(card.leave(&"a", Spot::Item), Timer::Keep);
        card.open("b");
        assert!(card.shows(&"b") && !card.shows(&"a"));
    }

    #[test]
    fn passing_over_an_item_opens_nothing() {
        let mut card = HoverCard::default();
        assert_eq!(card.enter("a", Spot::Item), Timer::Open);
        assert_eq!(card.leave(&"a", Spot::Item), Timer::Stop);
        assert!(!card.hide());
    }

    #[test]
    fn hidden_by_a_click_it_waits_for_the_pointer_to_come_back() {
        let mut card = shown("a");
        assert!(card.hide());
        assert_eq!(card.leave(&"a", Spot::Item), Timer::Stop);
        assert_eq!(card.enter("a", Spot::Item), Timer::Open);
    }
}
