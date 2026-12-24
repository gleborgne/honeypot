//! What is left of a subscription (spec §14, "Subscription gauge"): the limit windows of an
//! account, as its harness last gave them.
//!
//! Nothing is worked out from the tokens HoneyPot counts: a level is read, or it is unknown.

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// Share used from which a window is worth a warning, in percent.
pub const DEFAULT_WARN_FROM: u8 = 80;

/// A reading older than this is shown as old: work done elsewhere may have changed it.
pub const OLD_AFTER: SignedDuration = SignedDuration::from_mins(30);

/// One limit of a subscription, as the harness gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitWindow {
    /// Stable name of the window for this harness (`five_hour`, `primary`…).
    pub id: String,
    /// How long the window lasts. `None`: the harness does not say.
    #[serde(default)]
    pub minutes: Option<u32>,
    /// What the window limits when it is not the whole account: a model, a group of models.
    #[serde(default)]
    pub scope: Option<String>,
    /// Share used, in percent. `None`: unknown.
    #[serde(default)]
    pub used: Option<u8>,
    #[serde(default)]
    pub resets_at: Option<Timestamp>,
}

impl LimitWindow {
    /// A share given in percent, rounded down: 100 always means that the limit is reached.
    pub fn percent(used: f64) -> Option<u8> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to 100
        used.is_finite().then(|| used.clamp(0.0, 100.0) as u8)
    }
}

/// What a harness says of the limits of its account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitReport {
    pub windows: Vec<LimitWindow>,
    /// Every window is there: those it leaves out are gone. Otherwise only some changed.
    #[serde(default)]
    pub whole: bool,
}

/// A window, and when it was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitReading {
    #[serde(flatten)]
    pub window: LimitWindow,
    pub read_at: Timestamp,
}

impl LimitReading {
    /// The share used, in percent. `None`: unknown, also when the window started again since
    /// the reading.
    pub fn used(&self, now: Timestamp) -> Option<u8> {
        match self.window.resets_at {
            Some(reset) if reset <= now => None,
            _ => self.window.used,
        }
    }

    /// When the window starts again, while that is still to come.
    pub fn resets_at(&self, now: Timestamp) -> Option<Timestamp> {
        self.window.resets_at.filter(|reset| *reset > now)
    }

    pub fn is_old(&self, now: Timestamp) -> bool {
        now.duration_since(self.read_at) > OLD_AFTER
    }

    /// Nothing is left before the reset.
    pub fn is_reached(&self, now: Timestamp) -> bool {
        self.used(now) == Some(100)
    }

    /// Names this window until its reset: a warning is given once for it.
    pub fn period(&self) -> String {
        match self.window.resets_at {
            // The hour of a reset may move by a few seconds from one reading to the next.
            Some(reset) => format!("{}@{}", self.window.id, (reset.as_second() + 300) / 600),
            None => self.window.id.clone(),
        }
    }
}

/// The windows of one account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountLimits {
    #[serde(default)]
    pub windows: Vec<LimitReading>,
}

impl AccountLimits {
    /// Takes what the harness just said.
    pub fn take(&mut self, report: LimitReport, now: Timestamp) {
        let known = std::mem::take(&mut self.windows);
        let read = |window| LimitReading {
            window,
            read_at: now,
        };
        if report.whole {
            self.windows = report.windows.into_iter().map(read).collect();
            return;
        }
        self.windows = known;
        for mut window in report.windows {
            let Some(kept) = self.windows.iter_mut().find(|w| w.window.id == window.id) else {
                self.windows.push(read(window));
                continue;
            };
            if window.used.is_none() {
                continue;
            }
            window.minutes = window.minutes.or(kept.window.minutes);
            window.scope = window.scope.or_else(|| kept.window.scope.take());
            window.resets_at = window.resets_at.or_else(|| kept.resets_at(now));
            *kept = read(window);
        }
    }

    /// The window with the least left. `None`: no level is known.
    pub fn tightest(&self, now: Timestamp) -> Option<&LimitReading> {
        self.windows
            .iter()
            .filter(|w| w.used(now).is_some())
            // Two full windows: the one that keeps the account waiting the longest.
            .max_by_key(|w| (w.used(now), w.resets_at(now)))
    }

    /// The windows used from `share` percent on, the tightest first.
    pub fn from_share(&self, share: u8, now: Timestamp) -> Vec<&LimitReading> {
        let mut found: Vec<_> = self
            .windows
            .iter()
            .filter(|w| w.used(now).is_some_and(|used| used >= share))
            .collect();
        found.sort_by_key(|w| std::cmp::Reverse((w.used(now), w.resets_at(now))));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_900_000_000 + minutes * 60).unwrap()
    }

    fn window(id: &str, used: Option<u8>, reset: Option<i64>) -> LimitWindow {
        LimitWindow {
            id: id.into(),
            minutes: Some(300),
            scope: None,
            used,
            resets_at: reset.map(at),
        }
    }

    fn report(whole: bool, windows: Vec<LimitWindow>) -> LimitReport {
        LimitReport { windows, whole }
    }

    #[test]
    fn a_window_that_started_again_is_unknown() {
        let mut limits = AccountLimits::default();
        limits.take(report(true, vec![window("a", Some(90), Some(10))]), at(0));
        assert_eq!(limits.windows[0].used(at(9)), Some(90));
        assert_eq!(limits.windows[0].used(at(10)), None);
        assert_eq!(limits.windows[0].resets_at(at(10)), None);
        assert!(limits.tightest(at(10)).is_none());
    }

    #[test]
    fn a_reading_gets_old() {
        let mut limits = AccountLimits::default();
        limits.take(report(true, vec![window("a", Some(1), None)]), at(0));
        assert!(!limits.windows[0].is_old(at(30)));
        assert!(limits.windows[0].is_old(at(31)));
    }

    #[test]
    fn a_partial_report_changes_only_its_windows() {
        let mut limits = AccountLimits::default();
        limits.take(
            report(
                true,
                vec![
                    window("a", Some(10), Some(60)),
                    window("b", Some(20), Some(90)),
                ],
            ),
            at(0),
        );
        limits.take(
            report(
                false,
                vec![window("a", Some(30), None), window("b", None, None)],
            ),
            at(5),
        );
        let read: Vec<_> = limits
            .windows
            .iter()
            .map(|w| (w.window.used, w.window.resets_at, w.read_at))
            .collect();
        assert_eq!(
            read,
            [
                (Some(30), Some(at(60)), at(5)),
                (Some(20), Some(at(90)), at(0))
            ]
        );
        // A whole report forgets the windows it leaves out.
        limits.take(report(true, vec![window("b", Some(1), None)]), at(6));
        assert_eq!(limits.windows.len(), 1);
    }

    #[test]
    fn the_tightest_window_comes_first() {
        let mut limits = AccountLimits::default();
        limits.take(
            report(
                true,
                vec![
                    window("a", Some(100), Some(60)),
                    window("b", Some(100), Some(90)),
                    window("c", None, None),
                    window("d", Some(79), Some(5)),
                ],
            ),
            at(0),
        );
        assert_eq!(limits.tightest(at(0)).unwrap().window.id, "b");
        let from: Vec<_> = limits
            .from_share(80, at(0))
            .iter()
            .map(|w| w.window.id.as_str())
            .collect();
        assert_eq!(from, ["b", "a"]);
    }

    #[test]
    fn a_share_is_rounded_down() {
        assert_eq!(LimitWindow::percent(99.9), Some(99));
        assert_eq!(LimitWindow::percent(140.0), Some(100));
        assert_eq!(LimitWindow::percent(f64::NAN), None);
    }

    #[test]
    fn a_period_lasts_until_the_reset() {
        let reading = |seconds: i64| LimitReading {
            window: LimitWindow {
                resets_at: Timestamp::from_second(1_900_000_200 + seconds).ok(),
                ..window("a", Some(90), None)
            },
            read_at: at(0),
        };
        assert_eq!(reading(0).period(), reading(2).period());
        assert_ne!(reading(0).period(), reading(18_000).period());
    }
}
