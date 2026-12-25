//! A gesture that can be taken back for a few seconds. What cannot be undone by the service is
//! only sent once that time is over: until then the screen alone knows it.

use std::time::{Duration, Instant};

/// How long "Undo" stays.
pub const KEPT: Duration = Duration::from_secs(6);

/// The last gesture; one at a time.
#[derive(Debug)]
pub struct Undo<T> {
    last: Option<(T, Instant)>,
}

impl<T> Default for Undo<T> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<T> Undo<T> {
    /// A new gesture. Answers the one before, that can no longer be taken back: carry it out.
    #[must_use]
    pub fn start(&mut self, what: T, now: Instant) -> Option<T> {
        self.last.replace((what, now + KEPT)).map(|(what, _)| what)
    }

    /// What can still be taken back.
    pub fn current(&self) -> Option<&T> {
        self.last.as_ref().map(|(what, _)| what)
    }

    /// The same, to say more about it.
    pub fn current_mut(&mut self) -> Option<&mut T> {
        self.last.as_mut().map(|(what, _)| what)
    }

    /// The gesture whose time is over: carry it out.
    #[must_use]
    pub fn due(&mut self, now: Instant) -> Option<T> {
        let over = self.last.as_ref().is_some_and(|(_, until)| *until <= now);
        self.last.take_if(|_| over).map(|(what, _)| what)
    }

    /// The human takes it back.
    #[must_use]
    pub fn undo(&mut self) -> Option<T> {
        self.last.take().map(|(what, _)| what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_carried_out_once_when_its_time_is_over() {
        let now = Instant::now();
        let mut undo = Undo::default();
        assert_eq!(undo.start("hide", now), None);
        assert_eq!(undo.due(now + KEPT - Duration::from_millis(1)), None);
        assert_eq!(undo.current(), Some(&"hide"));
        assert_eq!(undo.due(now + KEPT), Some("hide"));
        assert_eq!(undo.due(now + KEPT), None);
        assert_eq!(undo.current(), None);
    }

    #[test]
    fn taken_back_it_is_never_carried_out() {
        let now = Instant::now();
        let mut undo = Undo::default();
        let _ = undo.start("hide", now);
        assert_eq!(undo.undo(), Some("hide"));
        assert_eq!(undo.due(now + KEPT), None);
        assert_eq!(undo.undo(), None);
    }

    #[test]
    fn another_gesture_carries_out_the_one_before() {
        let now = Instant::now();
        let mut undo = Undo::default();
        let _ = undo.start("first", now);
        let later = now + Duration::from_secs(4);
        assert_eq!(undo.start("second", later), Some("first"));
        // The second has its whole time.
        assert_eq!(undo.due(now + KEPT), None);
        assert_eq!(undo.due(later + KEPT), Some("second"));
    }
}
