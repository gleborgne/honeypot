//! Who waits for a task (docs/UX-SPEC.md, B4): the tasks it holds alone, and the order that puts
//! the answers that free the most work first.

use std::cmp::Reverse;
use std::collections::HashSet;

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::{KanbanColumn, TaskId};
use serde::{Deserialize, Serialize};

use crate::board::Row;

/// The order of the tasks that wait for the human. The overdue ones come first in both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// The oldest request first.
    #[default]
    Oldest,
    /// The task that holds the most others first.
    Unblocks,
}

/// The tasks not started whose only unfinished direct prerequisite is `task`, whatever the filter
/// of the screen. For A → B → C, A holds B only: C waits for B.
pub fn held_by<'a>(task: &TaskId, tasks: &'a [BoardTask]) -> Vec<&'a BoardTask> {
    let unfinished: HashSet<&TaskId> = tasks
        .iter()
        .filter(|t| t.column != KanbanColumn::Done)
        .map(|t| &t.id)
        .collect();
    tasks
        .iter()
        .filter(|t| t.status.is_none() && t.closed_at.is_none() && t.column == KanbanColumn::Todo)
        .filter(|t| {
            let left: HashSet<&TaskId> = t
                .depends_on
                .iter()
                .filter(|id| unfinished.contains(id))
                .collect();
            left.len() == 1 && left.contains(task)
        })
        .collect()
}

/// "2 tasks wait for the end of this one"; `None` when no task does.
pub fn held_text(task: &TaskId, tasks: &[BoardTask]) -> Option<String> {
    let held = held_by(task, tasks).len();
    (held > 0).then(|| honeypot_i18n::trn("ui.board.held", held))
}

/// Puts the tasks that hold the most others first, after the overdue ones. Tasks that hold as
/// many keep their order.
pub fn sort_by_held(rows: &mut [Row], tasks: &[BoardTask]) {
    rows.sort_by_cached_key(|row| {
        let overdue = row.decision.as_ref().is_some_and(|d| d.overdue);
        (!overdue, Reverse(held_by(&row.task.id, tasks).len()))
    });
}

/// Does a yes to this request end the task? Only then do the tasks it holds become free: any
/// other answer starts another step, and they still wait for its end.
pub fn frees_them(decision: &Decision) -> bool {
    matches!(
        decision.body,
        DecisionBody::DiffReview {
            last_step: true,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::ServiceClient;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::ExecutionStatus;

    /// A draft of the demo, renamed.
    fn task(id: &str, depends_on: &[&str]) -> BoardTask {
        let tasks = MockClient::new().board().unwrap();
        let mut task = tasks.into_iter().find(|t| t.status.is_none()).unwrap();
        task.id = id.into();
        task.column = KanbanColumn::Todo;
        task.closed_at = None;
        task.depends_on = depends_on.iter().map(|id| TaskId::from(*id)).collect();
        task
    }

    fn done(id: &str) -> BoardTask {
        BoardTask {
            column: KanbanColumn::Done,
            status: Some(ExecutionStatus::Succeeded),
            ..task(id, &[])
        }
    }

    fn held(id: &str, tasks: &[BoardTask]) -> Vec<String> {
        let held = held_by(&TaskId::from(id), tasks);
        held.iter().map(|t| t.id.to_string()).collect()
    }

    #[test]
    fn only_the_direct_dependents_count() {
        let tasks = [task("a", &[]), task("b", &["a"]), task("c", &["b"])];
        assert_eq!(held("a", &tasks), ["b"]);
        assert_eq!(held("b", &tasks), ["c"]);
        assert!(held("c", &tasks).is_empty());
    }

    #[test]
    fn a_task_that_waits_for_two_counts_when_one_is_left() {
        let mut tasks = vec![task("a", &[]), task("z", &[]), task("b", &["a", "z"])];
        assert!(held("a", &tasks).is_empty());
        tasks[1] = done("z");
        assert_eq!(held("a", &tasks), ["b"]);
    }

    #[test]
    fn a_finished_task_holds_nobody() {
        let tasks = [done("a"), task("b", &["a"])];
        assert!(held("a", &tasks).is_empty());
    }

    #[test]
    fn a_deleted_prerequisite_or_one_named_twice_changes_nothing() {
        let tasks = [task("a", &[]), task("b", &["a", "gone", "a"])];
        assert_eq!(held("a", &tasks), ["b"]);
    }

    #[test]
    fn a_dependent_started_or_closed_does_not_wait() {
        let mut started = task("b", &["a"]);
        started.status = Some(ExecutionStatus::Running);
        started.column = KanbanColumn::InProgress;
        let mut closed = task("c", &["a"]);
        closed.closed_at = Some(jiff::Timestamp::now());
        assert!(held("a", &[task("a", &[]), started, closed]).is_empty());
    }

    #[test]
    fn the_sort_keeps_the_overdue_first() {
        let mock = MockClient::new();
        let mut tasks = mock.board().unwrap();
        let (cards, inbox) = (mock.kanban().unwrap(), mock.inbox().unwrap());
        let mut board = crate::board::board(&tasks, &cards, &inbox, None, jiff::Timestamp::now());
        let overdue = |row: &Row| row.decision.as_ref().is_some_and(|d| d.overdue);
        let late = board.your_turn.iter().filter(|r| overdue(r)).count();
        assert!(late > 0);
        let last = board.your_turn.last().unwrap().task.id.clone();
        for n in 0..5 {
            tasks.push(task(&format!("held-{n}"), &[last.as_str()]));
        }
        sort_by_held(&mut board.your_turn, &tasks);
        assert!(board.your_turn[..late].iter().all(overdue));
        assert_eq!(board.your_turn[late].task.id, last);
    }
}
