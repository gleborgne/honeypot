//! `visit.json`: until when the human saw what the tasks did.

use std::io;
use std::path::PathBuf;

use honeypot_core::{TaskId, Visit};
use jiff::Timestamp;

use crate::{DataLayout, read_json, write_json};

/// The mark of the human, in memory and on disk.
#[derive(Debug)]
pub struct VisitStore {
    path: PathBuf,
    visit: Visit,
}

impl VisitStore {
    /// Without a file that reads, this is the first start: nothing is new.
    pub fn open(layout: &DataLayout, now: Timestamp) -> Self {
        let path = layout.visit_file();
        let read = read_json(&path).unwrap_or_else(|e| {
            tracing::warn!(error = %e, path = %path.display(), "the visit mark does not read");
            None
        });
        let known = read.is_some();
        let mut store = Self {
            path,
            visit: read.unwrap_or_else(|| Visit::starting(now)),
        };
        if !known && let Err(e) = store.change(|_| {}) {
            tracing::warn!(error = %e, "the visit mark cannot be written");
        }
        store
    }

    pub fn visit(&self) -> &Visit {
        &self.visit
    }

    /// Nothing changes when the file cannot be written.
    pub fn change(&mut self, change: impl FnOnce(&mut Visit)) -> io::Result<&Visit> {
        let mut next = self.visit.clone();
        change(&mut next);
        write_json(&self.path, &next)?;
        self.visit = next;
        Ok(&self.visit)
    }

    /// Forgets the tasks that are gone.
    pub fn keep_tasks(&mut self, exists: impl Fn(&TaskId) -> bool) -> io::Result<()> {
        if !self.visit.clone().keep_tasks(&exists) {
            return Ok(());
        }
        self.change(|visit| {
            visit.keep_tasks(&exists);
        })
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
    }

    #[test]
    fn the_mark_outlives_the_service() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path().join("data"));
        let first = VisitStore::open(&layout, at(0));
        assert_eq!(first.visit(), &Visit::starting(at(0)));

        let mut again = VisitStore::open(&layout, at(5));
        assert_eq!(again.visit().mark, at(0));
        let opened = |visit: &mut Visit| {
            visit.opened.insert("t1".into(), at(6));
            visit.opened.insert("t2".into(), at(6));
            visit.read_document(&"t2".into(), "audit", 3);
        };
        again.change(opened).unwrap();
        again.keep_tasks(|task| task.as_str() == "t2").unwrap();
        let last = VisitStore::open(&layout, at(7));
        let tasks: Vec<_> = last.visit().opened.keys().map(TaskId::as_str).collect();
        assert_eq!(tasks, ["t2"]);
        assert_eq!(last.visit().read_version(&"t2".into(), "audit"), Some(3));
    }

    /// A task read on a phone by its document only was never "opened".
    #[test]
    fn the_reading_marks_of_a_gone_task_leave_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = VisitStore::open(&DataLayout::new(dir.path()), at(0));
        let read = |visit: &mut Visit| {
            visit.read_document(&"t1".into(), "audit", 1);
        };
        store.change(read).unwrap();
        store.keep_tasks(|_| false).unwrap();
        assert!(store.visit().read.is_empty());
    }

    #[test]
    fn a_broken_file_is_a_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        for broken in ["", "{", r#"{"mark": 3}"#] {
            std::fs::write(layout.visit_file(), broken).unwrap();
            let store = VisitStore::open(&layout, at(3));
            assert_eq!(store.visit(), &Visit::starting(at(3)));
            let written = read_json::<Visit>(&layout.visit_file()).unwrap();
            assert_eq!(written, Some(Visit::starting(at(3))));
        }
    }
}
