//! The last known levels of the accounts, kept in `limits.json` of the data folder.

use std::collections::BTreeMap;
use std::path::PathBuf;

use honeypot_core::accounts::GaugeState;
use honeypot_core::{AccountLimits, LimitReading, LimitReport};
use honeypot_store::{read_json, write_json};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;

/// A running agent repeats its limits at each turn: the same ones are not written again
/// before this.
const SAME_AGAIN: SignedDuration = SignedDuration::from_mins(1);

/// What is known of one account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    pub gauge: GaugeState,
    #[serde(flatten)]
    pub limits: AccountLimits,
    /// The windows whose warning was closed.
    pub seen: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: u32,
    accounts: BTreeMap<String, Level>,
}

#[derive(Debug)]
pub struct Levels {
    path: PathBuf,
    accounts: BTreeMap<String, Level>,
}

impl Levels {
    /// A broken file is forgotten: the levels are asked again at each start.
    pub fn open(path: PathBuf) -> Self {
        let file: File = match read_json(&path) {
            Ok(file) => file.unwrap_or_default(),
            Err(e) => {
                tracing::warn!(error = %e, "the last known limits are ignored");
                File::default()
            }
        };
        Self {
            path,
            accounts: file.accounts,
        }
    }

    pub fn get(&self, quota: &str) -> Option<&Level> {
        self.accounts.get(quota)
    }

    /// Takes what a harness said. Whether something changed.
    pub fn take(&mut self, quota: &str, report: LimitReport, now: Timestamp) -> bool {
        let level = self.accounts.entry(quota.to_owned()).or_default();
        let mut limits = level.limits.clone();
        limits.take(report, now);
        if level.gauge == GaugeState::Read && is_same_again(&level.limits, &limits) {
            return false;
        }
        level.gauge = GaugeState::Read;
        level.limits = limits;
        let periods: Vec<String> = level
            .limits
            .windows
            .iter()
            .map(LimitReading::period)
            .collect();
        level.seen.retain(|seen| periods.contains(seen));
        self.save();
        true
    }

    /// A harness did not say its limits. What was read before stays.
    pub fn no_answer(&mut self, quota: &str, gauge: GaugeState) -> bool {
        let level = self.accounts.entry(quota.to_owned()).or_default();
        if level.gauge == gauge {
            return false;
        }
        level.gauge = gauge;
        self.save();
        true
    }

    pub fn remove(&mut self, quota: &str) {
        if self.accounts.remove(quota).is_some() {
            self.save();
        }
    }

    /// What was left belonged to whoever was signed in.
    pub fn signed_out(&mut self, quota: &str) {
        let level = Level {
            gauge: GaugeState::Unavailable,
            ..Level::default()
        };
        self.accounts.insert(quota.to_owned(), level);
        self.save();
    }

    /// The person closed the warning of these windows.
    pub fn close_warnings(&mut self, quota: &str, periods: &[String]) -> bool {
        let Some(level) = self.accounts.get_mut(quota) else {
            return false;
        };
        let before = level.seen.len();
        for reading in &level.limits.windows {
            let period = reading.period();
            if periods.contains(&period) && !level.seen.contains(&period) {
                level.seen.push(period);
            }
        }
        let changed = level.seen.len() != before;
        if changed {
            self.save();
        }
        changed
    }

    /// The first reset still to come: from then on, a level is unknown.
    pub fn next_reset(&self, now: Timestamp) -> Option<Timestamp> {
        self.accounts
            .values()
            .flat_map(|level| &level.limits.windows)
            .filter_map(|w| w.resets_at(now))
            .min()
    }

    fn save(&self) {
        #[derive(Serialize)]
        struct Out<'a> {
            version: u32,
            accounts: &'a BTreeMap<String, Level>,
        }
        let out = Out {
            version: VERSION,
            accounts: &self.accounts,
        };
        if let Err(e) = write_json(&self.path, &out) {
            tracing::warn!(error = %e, "cannot write the last known limits");
        }
    }
}

fn is_same_again(old: &AccountLimits, new: &AccountLimits) -> bool {
    old.windows.len() == new.windows.len()
        && old.windows.iter().zip(&new.windows).all(|(old, new)| {
            old.window == new.window && new.read_at.duration_since(old.read_at) < SAME_AGAIN
        })
}

#[cfg(test)]
mod tests {
    use honeypot_core::LimitWindow;

    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_900_000_000 + minutes * 60).unwrap()
    }

    fn report(used: u8, reset: i64) -> LimitReport {
        LimitReport {
            windows: vec![LimitWindow {
                id: "week".into(),
                minutes: Some(10_080),
                scope: None,
                used: Some(used),
                resets_at: Some(at(reset)),
            }],
            whole: true,
        }
    }

    #[test]
    fn a_level_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("limits.json");
        let mut levels = Levels::open(path.clone());
        assert!(levels.take("claude/work", report(40, 60), at(0)));
        assert!(levels.no_answer("claude/work", GaugeState::Unavailable));

        let level = Levels::open(path).get("claude/work").cloned().unwrap();
        assert_eq!(level.gauge, GaugeState::Unavailable);
        assert_eq!(level.limits.windows[0].used(at(1)), Some(40));
        assert_eq!(level.limits.windows[0].read_at, at(0));
    }

    #[test]
    fn a_broken_file_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("limits.json");
        std::fs::write(&path, "{ nothing").unwrap();
        let mut levels = Levels::open(path);
        assert!(levels.get("claude").is_none());
        assert!(levels.take("claude", report(1, 60), at(0)));
    }

    #[test]
    fn the_same_limits_are_taken_again_after_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let mut levels = Levels::open(dir.path().join("limits.json"));
        assert!(levels.take("claude", report(40, 600), at(0)));
        assert!(!levels.take("claude", report(40, 600), at(0)));
        assert!(levels.take("claude", report(41, 600), at(0)));
        assert!(levels.take("claude", report(41, 600), at(2)));
    }

    #[test]
    fn a_warning_is_closed_for_one_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut levels = Levels::open(dir.path().join("limits.json"));
        levels.take("claude", report(85, 60), at(0));
        let period = levels.get("claude").unwrap().limits.windows[0].period();
        assert!(levels.close_warnings("claude", std::slice::from_ref(&period)));
        assert!(!levels.close_warnings("claude", std::slice::from_ref(&period)));
        assert!(!levels.close_warnings("codex", &["x".into()]));

        levels.take("claude", report(90, 60), at(5));
        assert_eq!(levels.get("claude").unwrap().seen, [period]);
        // The next window warns again.
        levels.take("claude", report(82, 600), at(70));
        assert!(levels.get("claude").unwrap().seen.is_empty());
    }

    #[test]
    fn the_next_reset_is_the_first_to_come() {
        let dir = tempfile::tempdir().unwrap();
        let mut levels = Levels::open(dir.path().join("limits.json"));
        levels.take("claude", report(1, 60), at(0));
        levels.take("codex", report(1, 30), at(0));
        assert_eq!(levels.next_reset(at(0)), Some(at(30)));
        assert_eq!(levels.next_reset(at(30)), Some(at(60)));
        assert_eq!(levels.next_reset(at(60)), None);
    }
}
