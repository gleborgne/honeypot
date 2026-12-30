//! When the app tells the service that the human is there. After 30 minutes without a word the
//! service starts a new visit, and what came since is new: a window left open all night on a
//! locked computer must not count as someone looking.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use honeypot_core::TaskId;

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

/// The windows of the app, `W` naming each one. The human is one person: what several windows show
/// is told to the service once.
#[derive(Debug)]
pub struct Windows<W> {
    presence: Presence,
    open: HashMap<W, Looked>,
}

impl<W> Default for Windows<W> {
    fn default() -> Self {
        Self {
            presence: Presence::default(),
            open: HashMap::new(),
        }
    }
}

/// How a window was at its last word.
#[derive(Debug, Default)]
struct Looked {
    visible: bool,
    active: bool,
    /// The task whose page it shows.
    page: Option<TaskId>,
}

impl<W: Copy + Eq + Hash> Windows<W> {
    /// [`Presence::is_due`], for all the windows together.
    pub fn is_due(&mut self, window: W, visible: bool, active: bool, now: Instant) -> bool {
        let looked = self.open.entry(window).or_default();
        (looked.visible, looked.active) = (visible, active);
        let visible = self.open.values().any(|looked| looked.visible);
        let active = self.open.values().any(|looked| looked.active);
        self.presence.is_due(visible, active, now)
    }

    /// The window shows the page of another task, or of none. The tasks to say as opened: the one
    /// that leaves too, since what came while it was on screen was seen. Not the ones that another
    /// window shows.
    pub fn turn_to(&mut self, window: W, page: Option<TaskId>) -> Vec<TaskId> {
        let looked = self.open.entry(window).or_default();
        if looked.page == page {
            return Vec::new();
        }
        let left = std::mem::replace(&mut looked.page, page.clone());
        let others = self.open.iter().filter(|(other, _)| **other != window);
        let mut told: Vec<TaskId> = left.into_iter().chain(page).collect();
        told.retain(|task| !others.clone().any(|(_, l)| l.page.as_ref() == Some(task)));
        told
    }

    /// The window is closed: the task to say as opened, if any. The next window says at once that
    /// the human is back.
    pub fn close(&mut self, window: &W) -> Option<TaskId> {
        let page = self.open.remove(window)?.page;
        if self.open.is_empty() {
            self.presence = Presence::default();
        }
        page.filter(|task| !self.open.values().any(|l| l.page.as_ref() == Some(task)))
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
    fn two_windows_say_it_once() {
        let start = Instant::now();
        let mut windows = Windows::default();
        assert!(windows.is_due(1, true, true, start));
        assert!(!windows.is_due(2, true, false, start));
        // One of them is put aside: the human is still there.
        assert!(!windows.is_due(1, false, false, after(start, 10)));
        assert!(!windows.is_due(2, true, true, after(start, 10)));
        assert!(windows.is_due(2, true, true, after(start, 60)));
        assert!(!windows.is_due(1, false, false, after(start, 60)));
    }

    #[test]
    fn a_task_on_two_windows_is_opened_once_and_left_once() {
        let task = |id: &str| TaskId::from(id);
        let mut windows = Windows::default();
        assert_eq!(windows.turn_to(1, Some(task("a"))), [task("a")]);
        assert!(windows.turn_to(1, Some(task("a"))).is_empty());
        assert!(windows.turn_to(2, Some(task("a"))).is_empty());
        // It is still on the second window.
        assert_eq!(windows.turn_to(1, Some(task("b"))), [task("b")]);
        assert_eq!(windows.close(&2), Some(task("a")));
        assert_eq!(windows.turn_to(1, None), [task("b")]);
        assert_eq!(windows.close(&1), None);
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
