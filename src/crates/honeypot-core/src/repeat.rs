//! The tasks that come back (spec §8, "Recurring tasks"): what to create, and when.

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::{KanbanColumn, TaskId};

/// Launches refused in a row before the repetition stops by itself.
pub const MAX_REPEAT_FAILURES: u32 = 3;

/// The days a task comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum Rhythm {
    Day,
    /// From Monday to Friday.
    Weekday,
    /// 1 is Monday, 7 is Sunday.
    Week {
        day: i8,
    },
    /// In a shorter month, its last day.
    Month {
        day: i8,
    },
}

/// When a task comes back, in the time zone of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatTime {
    #[serde(flatten)]
    pub rhythm: Rhythm,
    pub hour: i8,
    pub minute: i8,
}

impl RepeatTime {
    pub fn is_valid(&self) -> bool {
        let day = match self.rhythm {
            Rhythm::Day | Rhythm::Weekday => true,
            Rhythm::Week { day } => (1..=7).contains(&day),
            Rhythm::Month { day } => (1..=31).contains(&day),
        };
        day && (0..24).contains(&self.hour) && (0..60).contains(&self.minute)
    }

    fn holds(&self, date: Date) -> bool {
        match self.rhythm {
            Rhythm::Day => true,
            Rhythm::Weekday => !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday),
            Rhythm::Week { day } => date.weekday().to_monday_one_offset() == day,
            Rhythm::Month { day } => date.day() == day.min(date.days_in_month()),
        }
    }

    /// The first time after `after`. `None`: the time is not valid.
    pub fn next_after(&self, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        if !self.is_valid() {
            return None;
        }
        let mut date = zone.to_datetime(after).date();
        // A month and a day hold every rhythm.
        for _ in 0..33 {
            if self.holds(date) {
                let at = date.at(self.hour, self.minute, 0, 0);
                // An hour that does not exist that day (summer time) moves to the next one.
                let at = at.to_zoned_datetime(zone.clone()).ok()?.timestamp();
                if at > after {
                    return Some(at);
                }
            }
            date = date.checked_add(1.day()).ok()?;
        }
        None
    }
}

/// What the user writes of a task that comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatDraft {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    /// What the task is launched with, as for a launch by hand.
    pub orchestration: String,
    #[serde(flatten)]
    pub time: RepeatTime,
}

/// Why a repetition did not start its task the last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum RepeatTrouble {
    /// The task it made before is still open.
    StillOpen,
    Refused {
        code: String,
        message: String,
    },
}

/// A task that comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    pub id: String,
    #[serde(flatten)]
    pub draft: RepeatDraft,
    #[serde(default)]
    pub paused: bool,
    pub next: Timestamp,
    /// The last task it made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_task: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<RepeatTrouble>,
    /// Launches refused in a row.
    #[serde(default)]
    pub failures: u32,
}

/// A repetition, as the user reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatView {
    #[serde(flatten)]
    pub repeat: Repeat,
    /// Where its last task is. `None`: it made none, or it was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<KanbanColumn>,
}

/// The tasks that come back in a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRepeats {
    pub repeats: Vec<RepeatView>,
    /// Work stopped by an empty quota starts again by itself (every project).
    pub resume_on_reset: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(rhythm: Rhythm, hour: i8, after: &str) -> String {
        let zone = TimeZone::get("Europe/Paris").unwrap();
        let time = RepeatTime {
            rhythm,
            hour,
            minute: 0,
        };
        let at = time.next_after(after.parse().unwrap(), &zone).unwrap();
        zone.to_datetime(at)
            .strftime("%a %Y-%m-%d %H:%M")
            .to_string()
    }

    #[test]
    fn each_rhythm_finds_its_next_day() {
        // A Tuesday, 10:00 in Paris.
        let now = "2026-12-29T09:00:00Z";
        assert_eq!(next(Rhythm::Day, 2, now), "Wed 2026-12-30 02:00");
        assert_eq!(next(Rhythm::Day, 11, now), "Tue 2026-12-29 11:00");
        assert_eq!(
            next(Rhythm::Week { day: 1 }, 9, now),
            "Mon 2027-01-04 09:00"
        );
        assert_eq!(
            next(Rhythm::Week { day: 2 }, 9, now),
            "Tue 2027-01-05 09:00"
        );
        assert_eq!(
            next(Rhythm::Month { day: 31 }, 9, now),
            "Thu 2026-12-31 09:00"
        );
        let friday = "2027-01-01T12:00:00Z";
        assert_eq!(next(Rhythm::Weekday, 9, friday), "Mon 2027-01-04 09:00");
        let february = "2027-02-01T12:00:00Z";
        assert_eq!(
            next(Rhythm::Month { day: 31 }, 9, february),
            "Sun 2027-02-28 09:00"
        );
    }

    #[test]
    fn the_hour_of_the_clock_stays_when_the_season_changes() {
        // Summer time starts on 2027-03-28 at 02:00.
        assert_eq!(
            next(Rhythm::Day, 9, "2027-03-27T12:00:00Z"),
            "Sun 2027-03-28 09:00"
        );
        assert_eq!(
            next(Rhythm::Day, 2, "2027-03-27T12:00:00Z"),
            "Sun 2027-03-28 03:00"
        );
    }

    #[test]
    fn a_time_that_does_not_exist_has_no_next() {
        let bad = RepeatTime {
            rhythm: Rhythm::Week { day: 8 },
            hour: 9,
            minute: 0,
        };
        assert_eq!(bad.next_after(Timestamp::UNIX_EPOCH, &TimeZone::UTC), None);
    }

    #[test]
    fn it_reads_as_it_is_written() {
        let text = r#"{"title":"Libraries","orchestration":"agent:dev","every":"week","day":1,"hour":9,"minute":0}"#;
        let draft: RepeatDraft = serde_json::from_str(text).unwrap();
        assert_eq!(draft.time.rhythm, Rhythm::Week { day: 1 });
        let again = serde_json::to_string(&draft).unwrap();
        assert_eq!(serde_json::from_str::<RepeatDraft>(&again).unwrap(), draft);
    }
}
