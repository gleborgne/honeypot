//! The visit mark of the demo: the human left yesterday evening, and opened two tasks since.

use honeypot_core::{TaskId, Visit};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};

use super::board::BIG_TASK;
use super::{MockClient, mock_ago, mock_epoch};
use crate::{ClientResult, VisitClient};

/// Yesterday at 18:40, on the clock of this PC.
fn yesterday_evening() -> Timestamp {
    let today = mock_epoch()
        .to_zoned_datetime(TimeZone::system())
        .start_of_day();
    today
        .and_then(|day| day.checked_sub(Span::new().days(1)))
        .and_then(|day| day.checked_add(Span::new().hours(18).minutes(40)))
        .map_or_else(|_| mock_ago(20 * 3600), |at| at.timestamp())
}

pub(super) fn sample_visit() -> Visit {
    let mut visit = Visit {
        opened: [("t-csv", 5), ("t-schema", 7)]
            .into_iter()
            .map(|(task, minutes)| (TaskId::from(task), mock_ago(minutes * 60)))
            .collect(),
        ..Visit::starting(yesterday_evening())
    };
    // The audit got a second version since.
    visit.read_document(&TaskId::from(BIG_TASK), "audit-performance", 1);
    visit
}

impl VisitClient for MockClient {
    fn visit(&self) -> ClientResult<Option<Visit>> {
        Ok(Some(self.lock().visit.clone()))
    }

    /// The demo keeps its mark: it is always "yesterday evening" until it is moved by hand.
    fn present(&self) -> ClientResult<()> {
        Ok(())
    }

    fn seen(&self) -> ClientResult<Option<Timestamp>> {
        let mut state = self.lock();
        let old = std::mem::replace(&mut state.visit.mark, Timestamp::now());
        state.changed();
        Ok(Some(old))
    }

    fn put_visit(&self, mark: Timestamp) -> ClientResult<()> {
        let mut state = self.lock();
        state.visit.mark = mark;
        state.changed();
        Ok(())
    }

    fn summary_seen(&self, task: &TaskId, mark: Timestamp) -> ClientResult<()> {
        let mut state = self.lock();
        state.visit.summary_seen(task.clone(), mark);
        state.changed();
        Ok(())
    }

    fn task_opened(&self, task: &TaskId) -> ClientResult<()> {
        let mut state = self.lock();
        state.visit.opened.insert(task.clone(), Timestamp::now());
        state.changed();
        Ok(())
    }
}
