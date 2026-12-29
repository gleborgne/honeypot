//! Every open and closed task side by side: what lists, kanbans and dependencies read.
//!
//! Not a projection: each task has its own journal ([`TaskState`]) and the to-do order is in
//! the global one. The service assembles a board from them.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::task::{ProposalRecord, ScheduledLaunch, TaskRecord, TaskState};
use crate::groups::task_scope;
use crate::{ExecutionId, ExecutionStatus, KanbanColumn, ProjectId, ProjectTree, TaskId};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskBoard {
    pub tasks: BTreeMap<TaskId, TaskRecord>,
    /// Priority order of the To-do column, most urgent first. Only open tasks of the
    /// board; see [`TaskBoard::todo_rank`].
    pub todo_order: Vec<TaskId>,
    /// Scheduled launches, by task (§8).
    pub scheduled: BTreeMap<TaskId, ScheduledLaunch>,
    /// Task proposals from agents that wait for the human, by proposal id.
    pub proposals: BTreeMap<String, ProposalRecord>,
    /// Stall alerts the human dismissed, by execution (alert ids).
    pub dismissed_alerts: BTreeMap<ExecutionId, BTreeSet<String>>,
}

impl TaskBoard {
    /// Assembles the board. Tasks being deleted are left out, and so is every reference
    /// to a task or a group that is gone. The groups of `tree` say what a task linked to one
    /// covers.
    pub fn new(
        states: impl IntoIterator<Item = TaskState>,
        todo_order: &[TaskId],
        tree: &ProjectTree,
    ) -> Self {
        let mut board = Self::default();
        for state in states {
            let (Some(task), Some(record), false) = (state.task, state.record, state.deleting)
            else {
                continue;
            };
            if let Some(launch) = state.scheduled {
                board.scheduled.insert(task.clone(), launch);
            }
            board.proposals.extend(state.proposals);
            board.dismissed_alerts.extend(state.dismissed_alerts);
            board.tasks.insert(task, record);
        }
        let known: BTreeSet<TaskId> = board.tasks.keys().cloned().collect();
        for record in board.tasks.values_mut() {
            record.depends_on.retain(|d| known.contains(d));
            record.groups.retain(|g| tree.groups.contains_key(g));
            record.projects = task_scope(tree, &record.own_projects, &record.groups);
        }
        let mut seen = BTreeSet::new();
        board.todo_order = todo_order
            .iter()
            .filter(|t| {
                board.tasks.get(*t).is_some_and(|r| !r.is_closed()) && seen.insert((*t).clone())
            })
            .cloned()
            .collect();
        board
    }

    /// The tasks that cover `project`.
    pub fn of_project<'a>(
        &'a self,
        project: &'a ProjectId,
    ) -> impl Iterator<Item = (&'a TaskId, &'a TaskRecord)> {
        self.tasks
            .iter()
            .filter(move |(_, r)| r.projects.contains(project))
    }

    /// The human dismissed the stall alert `alert` of `execution`.
    pub fn alert_dismissed(&self, execution: &ExecutionId, alert: &str) -> bool {
        self.dismissed_alerts
            .get(execution)
            .is_some_and(|ids| ids.contains(alert))
    }

    /// Kanban column of `task` (`None` if the task does not exist).
    ///
    /// `status_of` gives the current status of an execution (from its
    /// `ExecutionState::status`); an execution without a known state counts as queued.
    pub fn kanban_column(
        &self,
        task: &TaskId,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> Option<KanbanColumn> {
        let record = self.tasks.get(task)?;
        let runs = KanbanColumn::from_execution(record.current_status(status_of));
        Some(record.column_with_review(runs))
    }

    /// Rank of `task` in the To-do column: its place in [`ProjectState::todo_order`],
    /// or `None` when the human never placed it (it then follows, by creation date).
    pub fn todo_rank(&self, task: &TaskId) -> Option<usize> {
        self.todo_order.iter().position(|t| t == task)
    }

    /// A task is blocked while one of its dependencies is not done (§8:
    /// "stays in To do with a blocked badge").
    pub fn is_blocked(
        &self,
        task: &TaskId,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> bool {
        let Some(record) = self.tasks.get(task) else {
            return false;
        };
        record.depends_on.iter().any(|dep| {
            self.kanban_column(dep, &status_of)
                .is_some_and(|c| c != KanbanColumn::Done)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TaskEvent;
    use crate::projection::{Projection, test_util::envelopes};

    fn task(id: &str, project: &str, more: Vec<TaskEvent>) -> TaskState {
        let mut events = vec![TaskEvent::TaskCreated {
            task: id.into(),
            title: format!("Task {id}"),
            projects: vec![project.into()],
            groups: vec![],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        }];
        events.extend(more);
        TaskState::replay(&envelopes(events))
    }

    fn waits_for(task: &str) -> TaskEvent {
        TaskEvent::TaskDependencyAdded {
            depends_on: task.into(),
        }
    }

    fn runs(execution: &str) -> TaskEvent {
        TaskEvent::ExecutionCreated {
            chat: None,
            execution: execution.into(),
            project: "api".into(),
            orchestration: "default".into(),
            origin: None,
        }
    }

    #[test]
    fn the_latest_execution_drives_the_column_and_dependencies_block() {
        // The dependency is in another project.
        let board = TaskBoard::new(
            [
                task("a", "api", vec![runs("e1"), runs("e2")]),
                task("b", "web", vec![waits_for("a")]),
            ],
            &[],
            &ProjectTree::default(),
        );
        let (a, b) = (TaskId::from("a"), TaskId::from("b"));
        let status = |e: &ExecutionId| match e.as_str() {
            "e1" => Some(ExecutionStatus::Failed),
            _ => Some(ExecutionStatus::WaitingReview),
        };
        assert_eq!(
            board.kanban_column(&a, status),
            Some(KanbanColumn::ToReview)
        );
        assert_eq!(board.kanban_column(&b, status), Some(KanbanColumn::Todo));
        assert!(board.is_blocked(&b, status));
        assert!(!board.is_blocked(&b, |_| Some(ExecutionStatus::Succeeded)));
        // Unknown execution state: counted as in progress.
        assert_eq!(
            board.kanban_column(&a, |_| None),
            Some(KanbanColumn::InProgress)
        );
        let web: Vec<_> = board
            .of_project(&"web".into())
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(web, [b]);
    }

    #[test]
    fn a_task_being_deleted_is_gone_and_blocks_nobody() {
        let board = TaskBoard::new(
            [
                task("a", "api", vec![TaskEvent::TaskDeleting]),
                task("b", "api", vec![waits_for("a"), waits_for("ghost")]),
            ],
            &["a".into(), "b".into()],
            &ProjectTree::default(),
        );
        assert_eq!(board.tasks.len(), 1);
        assert!(board.tasks[&TaskId::from("b")].depends_on.is_empty());
        assert_eq!(board.todo_order, [TaskId::from("b")]);
    }

    #[test]
    fn a_task_linked_to_a_group_covers_what_the_group_holds() {
        let linked = TaskEvent::ProjectsLinked {
            projects: vec!["web".into()],
            groups: vec!["shop".into(), "ghost".into()],
        };
        let mut tree = ProjectTree::default();
        let covered = |tree: &ProjectTree| {
            let board = TaskBoard::new([task("a", "api", vec![linked.clone()])], &[], tree);
            board.tasks[&TaskId::from("a")].clone()
        };
        assert!(covered(&tree).groups.is_empty());
        tree.create(&"shop".into(), "Shop", None, &[], &["api".into()]);
        assert_eq!(covered(&tree).projects, ["web".into(), "api".into()]);
        // The group fills up: the task follows.
        tree.place(&"cart".into(), Some(&"shop".into()));
        let record = covered(&tree);
        assert_eq!(record.projects.len(), 3);
        assert_eq!(record.main_project(), Some(&"web".into()));
        assert_eq!(record.own_projects, ["web".into()]);
    }

    #[test]
    fn the_todo_order_keeps_known_open_tasks_once() {
        let board = TaskBoard::new(
            [
                task("a", "api", vec![TaskEvent::TaskClosed]),
                task("b", "api", vec![]),
                task("c", "api", vec![]),
            ],
            &["c".into(), "ghost".into(), "a".into(), "c".into()],
            &ProjectTree::default(),
        );
        assert_eq!(board.todo_order, [TaskId::from("c")]);
        assert_eq!(board.todo_rank(&"c".into()), Some(0));
        assert_eq!(board.todo_rank(&"b".into()), None);
    }
}
