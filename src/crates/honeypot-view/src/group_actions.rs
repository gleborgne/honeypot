//! "Close all" and "Delete all" on a group of tasks: which tasks go, one after the other, and what
//! came out of each.

use honeypot_client::api;
use honeypot_client::board::{BoardTask, DeletionPreview};
use honeypot_client::{ReleaseOutcome, ReleasedLine};
use honeypot_core::{ProjectId, TaskId};

use crate::board::{Group, Row};
use crate::row_actions::{RowAction, row_actions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupAction {
    Close,
    Delete,
}

/// What the menu of a group offers: nothing on what is still to do.
pub fn group_actions(group: Group) -> &'static [GroupAction] {
    match group {
        Group::DoneToday | Group::DoneEarlier => &[GroupAction::Close, GroupAction::Delete],
        Group::Closed => &[GroupAction::Delete],
        Group::YourTurn | Group::Moving | Group::Waiting | Group::Later => &[],
    }
}

/// What came out of one task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// With what the service kept, or could not free.
    Done(Vec<ReleasedLine>),
    /// Deleted, but this folder is still there.
    Leftover(String),
    /// Its work changed since the human read the list: not deleted.
    Changed,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatchTask {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
    /// What its deletion would lose, once the service looked.
    pub preview: Option<DeletionPreview>,
    pub outcome: Option<Outcome>,
}

impl BatchTask {
    fn new(task: &BoardTask) -> Self {
        Self {
            id: task.id.clone(),
            project: task
                .project()
                .cloned()
                .unwrap_or_else(|| api::NO_PROJECT.into()),
            title: task.title.clone(),
            preview: None,
            outcome: None,
        }
    }

    /// Its deletion loses work, or stops an agent.
    pub fn loses_work(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|p| !p.at_risk.is_empty() || !p.running.is_empty())
    }

    fn is_gone(&self) -> bool {
        matches!(self.outcome, Some(Outcome::Done(_) | Outcome::Leftover(_)))
    }
}

/// The tasks of a group, taken when the human opened the question: one that joins the group
/// afterwards is not touched.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub action: GroupAction,
    pub tasks: Vec<BatchTask>,
    /// The human said yes.
    pub started: bool,
}

impl Batch {
    /// `None` when the action fits no task of `rows`.
    pub fn new(action: GroupAction, rows: &[Row]) -> Option<Self> {
        let wanted = match action {
            GroupAction::Close => RowAction::Close,
            GroupAction::Delete => RowAction::Delete,
        };
        let tasks: Vec<_> = rows
            .iter()
            .filter(|row| row_actions(&row.task).contains(&wanted))
            .map(|row| BatchTask::new(&row.task))
            .collect();
        (!tasks.is_empty()).then_some(Self {
            action,
            tasks,
            started: false,
        })
    }

    /// The service still looks at what the deletion would lose.
    pub fn is_looking(&self) -> bool {
        self.action == GroupAction::Delete
            && self
                .tasks
                .iter()
                .any(|task| task.preview.is_none() && task.outcome.is_none())
    }

    /// The next task to close or delete.
    pub fn next(&self) -> Option<&BatchTask> {
        self.tasks.iter().find(|task| task.outcome.is_none())
    }

    pub fn is_busy(&self) -> bool {
        self.started && self.next().is_some()
    }

    pub fn is_over(&self) -> bool {
        self.next().is_none()
    }

    pub fn set_outcome(&mut self, id: &TaskId, outcome: Outcome) {
        if let Some(task) = self.tasks.iter_mut().find(|task| &task.id == id) {
            task.outcome = Some(outcome);
        }
    }

    /// How many have an answer, good or bad.
    pub fn handled(&self) -> usize {
        self.tasks.iter().filter(|t| t.outcome.is_some()).count()
    }

    /// How many are closed or deleted.
    pub fn gone(&self) -> usize {
        self.tasks.iter().filter(|task| task.is_gone()).count()
    }

    /// The tasks the human should read about at the end: something was kept, or went wrong.
    pub fn to_report(&self) -> impl Iterator<Item = (&BatchTask, &Outcome)> {
        self.tasks.iter().filter_map(|task| {
            let outcome = task.outcome.as_ref()?;
            let quiet = matches!(outcome, Outcome::Done(lines)
                if lines.iter().all(|line| line.outcome == ReleaseOutcome::Freed));
            (!quiet).then_some((task, outcome))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::ExecutionStatus;

    fn row(id: &str, status: ExecutionStatus) -> Row {
        let mut task = MockClient::new()
            .board()
            .unwrap()
            .into_iter()
            .find(|t| t.latest_execution.is_some())
            .unwrap();
        task.id = id.into();
        task.status = Some(status);
        task.agents = 0;
        task.closed_at = None;
        Row {
            task,
            group: Group::DoneToday,
            decision: None,
            more: 0,
            sentence: String::new(),
            tone: crate::board::Tone::Plain,
            done: 1.,
            progress: String::new(),
            when: String::new(),
        }
    }

    fn preview(token: &str) -> DeletionPreview {
        DeletionPreview {
            token: token.into(),
            needs_confirmation: false,
            running: Vec::new(),
            at_risk: Vec::new(),
            pull_requests: Vec::new(),
            files: 0,
        }
    }

    #[test]
    fn only_what_is_over_is_closed_or_deleted_at_once() {
        for group in Group::ALL {
            let over = matches!(group, Group::DoneToday | Group::DoneEarlier | Group::Closed);
            assert_eq!(!group_actions(group).is_empty(), over, "{group:?}");
        }
        assert_eq!(group_actions(Group::Closed), [GroupAction::Delete]);
    }

    #[test]
    fn a_task_that_works_again_is_left_alone() {
        let mut busy = row("busy", ExecutionStatus::Succeeded);
        busy.task.agents = 1;
        let rows = [busy, row("over", ExecutionStatus::Failed)];
        let batch = Batch::new(GroupAction::Close, &rows).unwrap();
        assert_eq!(batch.tasks.len(), 1);
        assert_eq!(batch.tasks[0].id.as_str(), "over");
        assert_eq!(Batch::new(GroupAction::Close, &rows[..1]), None);
    }

    #[test]
    fn the_tasks_go_one_after_the_other_and_a_failure_does_not_stop_the_rest() {
        let rows = ["a", "b", "c"].map(|id| row(id, ExecutionStatus::Succeeded));
        let mut batch = Batch::new(GroupAction::Delete, &rows).unwrap();
        assert!(batch.is_looking());
        for task in &mut batch.tasks {
            task.preview = Some(preview("t"));
        }
        assert!(!batch.is_looking() && !batch.is_busy());
        batch.started = true;
        for outcome in [
            Outcome::Done(Vec::new()),
            Outcome::Changed,
            Outcome::Leftover("C:/left".into()),
        ] {
            assert!(batch.is_busy());
            let next = batch.next().unwrap().id.clone();
            batch.set_outcome(&next, outcome);
        }
        assert!(batch.is_over() && !batch.is_busy());
        assert_eq!((batch.handled(), batch.gone()), (3, 2));
        let told: Vec<_> = batch
            .to_report()
            .map(|(task, _)| task.id.as_str())
            .collect();
        assert_eq!(told, ["b", "c"]);
    }
}
