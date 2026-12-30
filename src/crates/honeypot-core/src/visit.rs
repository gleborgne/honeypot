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
    /// Latest content actually presented in each summary, independent of opening a task.
    #[serde(default)]
    pub summaries: BTreeMap<TaskId, Timestamp>,
    /// The last version read of each document, by [`document_key`].
    #[serde(default)]
    pub read: BTreeMap<String, u32>,
}

/// What names a document of a task in [`Visit::read`].
pub fn document_key(task: &TaskId, document: &str) -> String {
    format!("{task}/{document}")
}

impl Visit {
    /// The first start: nothing is new.
    pub fn starting(now: Timestamp) -> Self {
        Self {
            mark: now,
            present_at: now,
            opened: BTreeMap::new(),
            summaries: BTreeMap::new(),
            read: BTreeMap::new(),
        }
    }

    /// The human has this version before their eyes. The mark only goes up: an old version opened
    /// again does not make the last one new. Says whether it moved.
    pub fn read_document(&mut self, task: &TaskId, document: &str, version: u32) -> bool {
        let read = self.read.entry(document_key(task, document)).or_default();
        let moves = version > *read;
        *read = version.max(*read);
        moves
    }

    pub fn read_version(&self, task: &TaskId, document: &str) -> Option<u32> {
        self.read.get(&document_key(task, document)).copied()
    }

    pub fn summary_seen(&mut self, task: TaskId, through: Timestamp) {
        let mark = self.summaries.entry(task).or_insert(through);
        *mark = (*mark).max(through);
    }

    /// Forgets the tasks `known` does not know. Says whether something went.
    pub fn keep_tasks(&mut self, known: impl Fn(&TaskId) -> bool) -> bool {
        let before = self.opened.len() + self.read.len() + self.summaries.len();
        self.summaries.retain(|task, _| known(task));
        self.opened.retain(|task, _| known(task));
        self.read.retain(|key, _| {
            key.split_once('/')
                .is_some_and(|(task, _)| known(&TaskId::from(task)))
        });
        before != self.opened.len() + self.read.len() + self.summaries.len()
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
    fn delayed_phone_receipt_does_not_rewind_or_read_a_document() {
        let mut visit = Visit::starting(at(1));
        let id = TaskId::from("a");
        visit.summary_seen(id.clone(), at(5));
        visit.summary_seen(id.clone(), at(3));
        assert_eq!(visit.summaries[&id], at(5));
        assert!(visit.opened.is_empty() && visit.read.is_empty());
        assert!(visit.keep_tasks(|_| false));
        assert!(visit.summaries.is_empty());
    }

    #[test]
    fn a_reading_mark_only_goes_up_and_leaves_with_its_task() {
        let mut visit = Visit::starting(at(0));
        let (task, other) = (TaskId::from("t1"), TaskId::from("t2"));
        assert!(visit.read_document(&task, "audit", 2));
        assert!(!visit.read_document(&task, "audit", 1));
        assert!(visit.read_document(&other, "audit", 1));
        assert_eq!(visit.read_version(&task, "audit"), Some(2));
        assert_eq!(visit.read_version(&task, "plan"), None);
        assert!(visit.keep_tasks(|t| *t == task));
        assert_eq!(visit.read_version(&other, "audit"), None);
        assert!(!visit.keep_tasks(|t| *t == task));
        // A file written before the marks existed.
        let old = r#"{"mark":"2026-01-01T00:00:00Z","present_at":"2026-01-01T00:00:00Z"}"#;
        assert!(serde_json::from_str::<Visit>(old).unwrap().read.is_empty());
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
