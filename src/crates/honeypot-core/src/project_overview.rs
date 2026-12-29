//! What a project is, at a glance (spec §9, the sheet of a project).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{HarnessKind, TaskId};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectOverview {
    /// What the project is for, in the words of the user.
    #[serde(default)]
    pub description: Option<String>,
    pub repos: Vec<RepoGlance>,
    /// The part of this project in the tokens of the last seven days.
    pub week: Vec<WeekShare>,
    #[serde(default)]
    pub next: Option<NextWork>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoGlance {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub branch: Option<String>,
    /// Where it is online: `github.com`.
    #[serde(default)]
    pub host: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeekShare {
    pub harness: HarnessKind,
    /// From 0 to 100, of what HoneyPot counted for this harness.
    pub percent: u8,
}

/// The next work that starts without the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextWork {
    pub title: String,
    pub at: Timestamp,
    /// `None`: a recurring task, whose task does not exist yet.
    #[serde(default)]
    pub task: Option<TaskId>,
}

/// The part of a project, rounded. A project that used something never reads 0 %.
pub fn share(own: u64, all: u64) -> u8 {
    if own == 0 || all == 0 {
        return 0;
    }
    let percent = (own.min(all) as f64 * 100.0 / all as f64).round();
    (percent as u8).max(1)
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn a_share_is_rounded_and_never_hides_some_work() {
        assert_eq!(share(0, 10), 0);
        assert_eq!(share(1, 0), 0);
        assert_eq!(share(1, 1000), 1);
        assert_eq!(share(2, 3), 67);
        assert_eq!(share(5, 5), 100);
    }
}
