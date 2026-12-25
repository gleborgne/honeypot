//! Until when the human saw what the tasks did.
//!
//! The service keeps the mark, so that the app and the phone agree on what is new. It does not
//! move while they look: only when they say they saw everything, or when they come back after
//! an absence.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::TaskId;

/// Without a sign of the human for longer than this, their next one opens a new visit.
pub const ABSENCE_MINUTES: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visit {
    /// What happened after it is new.
    pub mark: Timestamp,
    /// The last time an app or a phone was in view.
    pub present_at: Timestamp,
    /// When each task was last opened: nothing older is new in it.
    #[serde(default)]
    pub opened: BTreeMap<TaskId, Timestamp>,
}

impl Visit {
    /// The first start: nothing is new.
    pub fn starting(now: Timestamp) -> Self {
        Self {
            mark: now,
            present_at: now,
            opened: BTreeMap::new(),
        }
    }

    /// An app or a phone is in view at `now`.
    pub fn present(&mut self, now: Timestamp) {
        if now.duration_since(self.present_at).as_mins() >= ABSENCE_MINUTES {
            self.mark = self.present_at.max(self.mark);
        }
        self.present_at = self.present_at.max(now);
    }

    /// Something of `task` that happened at `at` was not seen.
    pub fn is_new(&self, task: &TaskId, at: Timestamp) -> bool {
        at > self.mark && self.opened.get(task).is_none_or(|seen| at > *seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
    }

    #[test]
    fn the_mark_stays_while_they_look_and_moves_after_an_absence() {
        let mut visit = Visit::starting(at(0));
        visit.present(at(1));
        visit.present(at(2));
        assert_eq!(visit.mark, at(0));
        visit.present(at(40));
        assert_eq!((visit.mark, visit.present_at), (at(2), at(40)));
        visit.present(at(41));
        assert_eq!(visit.mark, at(2));
    }

    #[test]
    fn an_opened_task_has_nothing_new_until_something_else_happens() {
        let mut visit = Visit::starting(at(0));
        let (task, other) = (TaskId::from("t1"), TaskId::from("t2"));
        visit.opened.insert(task.clone(), at(5));
        assert!(!visit.is_new(&task, at(4)));
        assert!(visit.is_new(&task, at(6)));
        assert!(visit.is_new(&other, at(4)));
        assert!(!visit.is_new(&other, at(0)));
    }
}
