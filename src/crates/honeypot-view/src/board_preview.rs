//! When the preview of a task shows on the Board: under the pointer after a rest, by a key on the
//! selected card, or kept on the right until it is let go. One floats and one is kept, at most.

use std::time::Duration;

use honeypot_core::TaskId;

use crate::hover_card::{HoverCard, Spot, Timer};

/// The pointer rests this long on a card first.
pub const OPEN_AFTER: Duration = Duration::from_millis(500);

/// Out of the card and of the preview, this long.
pub const CLOSE_AFTER: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub struct BoardPreview {
    hover: HoverCard<TaskId>,
    /// Opened by a key: the pointer, wherever it lies, does not take it away.
    by_key: bool,
    pinned: Option<TaskId>,
}

impl BoardPreview {
    /// The task whose preview floats next to its card.
    pub fn floating(&self) -> Option<&TaskId> {
        self.hover.shown()
    }

    pub fn is_by_key(&self) -> bool {
        self.by_key && self.floating().is_some()
    }

    pub fn pinned(&self) -> Option<&TaskId> {
        self.pinned.as_ref()
    }

    pub fn enter(&mut self, task: TaskId, spot: Spot) -> Timer {
        let is_pinned = spot == Spot::Item && self.pinned.as_ref() == Some(&task);
        let timer = self.hover.enter(task, spot);
        // Already told on the right: opens nothing, and what floats goes on closing.
        if is_pinned && timer == Timer::Open {
            return Timer::Keep;
        }
        if self.is_by_key() && timer == Timer::Open {
            return Timer::Stop;
        }
        timer
    }

    pub fn leave(&mut self, task: &TaskId, spot: Spot) -> Timer {
        let timer = self.hover.leave(task, spot);
        if self.is_by_key() {
            return Timer::Keep;
        }
        timer
    }

    /// The pointer rested on the card.
    pub fn open(&mut self, task: TaskId) {
        self.by_key = false;
        self.hover.open(task);
    }

    /// The key on the selected card: shows, or goes away.
    pub fn toggle(&mut self, task: TaskId) {
        if self.hover.shows(&task) {
            self.hide();
        } else {
            self.hover.open(task);
            self.by_key = true;
        }
    }

    /// Returns whether one was floating.
    pub fn hide(&mut self) -> bool {
        self.by_key = false;
        self.hover.hide()
    }

    /// Keeps it on the right, in place of the one kept before.
    pub fn pin(&mut self, task: TaskId) {
        self.hide();
        self.pinned = Some(task);
    }

    pub fn unpin(&mut self) -> bool {
        self.pinned.take().is_some()
    }

    /// Esc: what floats first, then what is kept. Returns whether something closed. `sees_pinned`:
    /// the window has room for the one on the right.
    pub fn escape(&mut self, sees_pinned: bool) -> bool {
        self.hide() || sees_pinned && self.unpin()
    }

    /// A task that left the Board takes its preview with it.
    pub fn retain(&mut self, exists: impl Fn(&TaskId) -> bool) {
        if self.floating().is_some_and(|task| !exists(task)) {
            self.hide();
        }
        self.pinned = self.pinned.take().filter(|task| exists(task));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> TaskId {
        TaskId::from(name)
    }

    fn floating(name: &str) -> BoardPreview {
        let mut preview = BoardPreview::default();
        assert_eq!(preview.enter(id(name), Spot::Item), Timer::Open);
        preview.open(id(name));
        preview
    }

    #[test]
    fn it_stays_while_the_pointer_goes_to_its_buttons() {
        let mut preview = floating("a");
        assert_eq!(preview.leave(&id("a"), Spot::Item), Timer::Close);
        assert_eq!(preview.enter(id("a"), Spot::Card), Timer::Stop);
        assert_eq!(preview.floating(), Some(&id("a")));
        assert_eq!(preview.leave(&id("a"), Spot::Card), Timer::Close);
        assert!(preview.hide());
    }

    #[test]
    fn opened_by_a_key_the_pointer_leaves_it_there() {
        let mut preview = BoardPreview::default();
        preview.toggle(id("a"));
        assert_eq!(preview.enter(id("b"), Spot::Item), Timer::Stop);
        assert_eq!(preview.leave(&id("b"), Spot::Item), Timer::Keep);
        assert_eq!(preview.floating(), Some(&id("a")));
        // The key on another card takes it; the same key again closes it.
        preview.toggle(id("b"));
        assert_eq!(preview.floating(), Some(&id("b")));
        preview.toggle(id("b"));
        assert_eq!(preview.floating(), None);
        // Then the pointer opens again.
        assert_eq!(preview.enter(id("a"), Spot::Item), Timer::Open);
    }

    #[test]
    fn one_is_kept_and_its_card_opens_nothing() {
        let mut preview = floating("a");
        preview.pin(id("a"));
        assert_eq!(
            (preview.floating(), preview.pinned()),
            (None, Some(&id("a")))
        );
        assert_eq!(preview.enter(id("a"), Spot::Item), Timer::Keep);
        // Another card still has its own, and can take the place.
        assert_eq!(preview.enter(id("b"), Spot::Item), Timer::Open);
        preview.open(id("b"));
        assert_eq!(preview.pinned(), Some(&id("a")));
        preview.pin(id("b"));
        assert_eq!(preview.pinned(), Some(&id("b")));
    }

    #[test]
    fn esc_closes_what_floats_then_what_is_kept() {
        let mut preview = floating("a");
        preview.pin(id("a"));
        preview.toggle(id("b"));
        assert!(preview.escape(true));
        assert_eq!(preview.pinned(), Some(&id("a")));
        // Not on the screen: Esc is for something else.
        assert!(!preview.escape(false));
        assert!(preview.escape(true));
        assert!(!preview.escape(true));
    }

    #[test]
    fn a_task_that_left_takes_its_preview_away() {
        let mut preview = floating("a");
        preview.pin(id("a"));
        preview.toggle(id("b"));
        preview.retain(|task| *task == id("a"));
        assert_eq!(
            (preview.floating(), preview.pinned()),
            (None, Some(&id("a")))
        );
        preview.retain(|_| false);
        assert_eq!(preview.pinned(), None);
    }
}
