//! When the app tells the service that the human is there. After 30 minutes without a word the
//! service starts a new visit, and what came since is new: a window left open all night on a
//! locked computer must not count as someone looking.

use std::time::{Duration, Instant};

/// Said this often while the window is in view.
const EVERY: Duration = Duration::from_secs(60);

/// A window in view that nobody used for this long is not looked at.
const UNUSED: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Default)]
pub struct Presence {
    used: Option<Instant>,
    said: Option<Instant>,
}

impl Presence {
    /// Is it time to say it? `visible`: the window is on the screen; `active`: it has the
    /// keyboard. Coming back is said at once.
    pub fn is_due(&mut self, visible: bool, active: bool, now: Instant) -> bool {
        if active || visible && self.used.is_none() {
            self.used = Some(now);
        }
        let used = self.used.is_some_and(|at| now.duration_since(at) < UNUSED);
        if !visible || !used {
            self.said = None;
            return false;
        }
        let due = self.said.is_none_or(|at| now.duration_since(at) >= EVERY);
        if due {
            self.said = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn it_is_said_every_minute_while_the_window_is_in_view() {
        let start = Instant::now();
        let mut presence = Presence::default();
        assert!(presence.is_due(true, true, start));
        assert!(!presence.is_due(true, true, after(start, 59)));
        assert!(presence.is_due(true, true, after(start, 60)));
        // Behind the editor, still on the screen.
        assert!(presence.is_due(true, false, after(start, 120)));
    }

    #[test]
    fn hidden_it_says_nothing_and_coming_back_is_said_at_once() {
        let start = Instant::now();
        let mut presence = Presence::default();
        assert!(presence.is_due(true, true, start));
        assert!(!presence.is_due(false, false, after(start, 70)));
        assert!(presence.is_due(true, true, after(start, 71)));
    }

    #[test]
    fn a_window_left_open_all_night_is_not_someone() {
        let start = Instant::now();
        let mut presence = Presence::default();
        assert!(presence.is_due(true, true, start));
        assert!(presence.is_due(true, false, after(start, 29 * 60)));
        assert!(!presence.is_due(true, false, after(start, 30 * 60)));
        assert!(!presence.is_due(true, false, after(start, 9 * 3600)));
        assert!(presence.is_due(true, true, after(start, 9 * 3600 + 1)));
    }
}
