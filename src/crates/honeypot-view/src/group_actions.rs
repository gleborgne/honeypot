//! "Close all" and "Delete all" on a group of tasks: which tasks go, one after the other, and what
//! came out of each.

use honeypot_client::api;
use honeypot_client::board::{BoardTask, DeletionPreview};
use honeypot_client::{ReleaseOutcome, ReleasedLine};
use honeypot_core::{ExecutionStatus, ProjectId, TaskId};

use crate::board::{Group, Row, at_work};
use crate::row_actions::{RowAction, ends_work, row_actions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupAction {
    Close,
    Delete,
}

/// What the menu of a group offers: nothing on what is still to do.
pub fn group_actions(group: Group) -> &'static [GroupAction] {
    match group {
        Group::Finished => &[GroupAction::Close, GroupAction::Delete],
        Group::Closed => &[GroupAction::Delete],
        Group::YourTurn
        | Group::Pinned
        | Group::Moving
        | Group::Waiting
        | Group::Later
        | Group::Snoozed => &[],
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
    Kept,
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

    pub fn safe(&self) -> bool {
        self.outcome.is_none()
            && self
                .preview
                .as_ref()
                .is_some_and(|p| !p.needs_confirmation && !self.loses_work())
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
    pub safe_only: bool,
    /// Number selected after the preview, excluding skipped tasks.
    pub selected: usize,
    /// The human said yes.
    pub started: bool,
    pub minimized: bool,
}

/// It waits for the human and nobody works in it: deleting it stops no one.
fn rests(row: &Row) -> bool {
    let waits = matches!(
        row.task.status,
        Some(ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview)
    );
    waits && at_work(&row.task) == 0
}

impl Batch {
    /// What works or waits is left alone: several at once are not stopped in one click. `None` when the action fits no task of `rows`.
    pub fn new(action: GroupAction, rows: &[Row]) -> Option<Self> {
        let wanted = match action {
            GroupAction::Close => RowAction::Close,
            GroupAction::Delete => RowAction::Delete,
        };
        let tasks: Vec<_> = rows
            .iter()
            .filter(|row| row_actions(&row.task).contains(&wanted))
            .filter(|row| !ends_work(&row.task) || (action == GroupAction::Delete && rests(row)))
            .map(|row| BatchTask::new(&row.task))
            .collect();
        (!tasks.is_empty()).then_some(Self {
            action,
            tasks,
            selected: 0,
            safe_only: false,
            started: false,
            minimized: false,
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

    pub fn start(&mut self, safe_only: bool, terminal: impl Fn(&TaskId) -> bool) {
        if self.started || self.is_looking() {
            return;
        }
        self.safe_only = safe_only;
        if safe_only {
            for task in &mut self.tasks {
                if task.outcome.is_none() && (!task.safe() || terminal(&task.id)) {
                    task.outcome = Some(Outcome::Kept);
                }
            }
        }
        self.selected = self.tasks.len() - self.handled();
        self.started = true;
        self.minimized = true;
    }

    /// A terminal may have started while an earlier task was being deleted.
    pub fn next_ready(&mut self, terminal: impl Fn(&TaskId) -> bool) -> Option<BatchTask> {
        for task in self.tasks.iter_mut().filter(|t| t.outcome.is_none()) {
            if self.safe_only && terminal(&task.id) {
                task.outcome = Some(Outcome::Kept);
            } else {
                return Some(task.clone());
            }
        }
        None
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

    /// Position in the confirmed selection, even when some previews failed.
    pub fn position(&self) -> usize {
        self.selected
            .saturating_sub(self.tasks.len() - self.handled())
            + 1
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
            group: Group::Finished,
            decision: None,
            more: 0,
            sentence: String::new(),
            tone: crate::board::Tone::Plain,
            landed: false,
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
    fn safe_batch_preserves_risks_terminals_and_failed_previews() {
        let rows =
            ["safe", "risk", "terminal", "error"].map(|id| row(id, ExecutionStatus::Succeeded));
        let mut batch = Batch::new(GroupAction::Delete, &rows).unwrap();
        batch.start(true, |_| false);
        assert!(!batch.started);
        for task in &mut batch.tasks[..3] {
            task.preview = Some(preview("t"));
        }
        batch.tasks[1].preview.as_mut().unwrap().needs_confirmation = true;
        batch.tasks[3].outcome = Some(Outcome::Failed("offline".into()));
        batch.start(true, |id| id.as_str() == "terminal");
        assert!(batch.minimized && batch.is_busy());
        assert_eq!((batch.position(), batch.selected), (1, 1));
        assert_eq!(batch.next().unwrap().id.as_str(), "safe");
        batch.minimized = false;
        batch.set_outcome(&"safe".into(), Outcome::Done(vec![]));
        assert!(batch.is_over());
        assert_eq!((batch.gone(), batch.to_report().count()), (1, 3));
    }

    #[test]
    fn safe_batch_rechecks_terminals_and_keeps_unknown_risks() {
        use honeypot_client::board::{RiskKind, WorkAtRisk};
        let rows = ["unknown", "late"].map(|id| row(id, ExecutionStatus::Succeeded));
        let mut batch = Batch::new(GroupAction::Delete, &rows).unwrap();
        for task in &mut batch.tasks {
            task.preview = Some(preview("t"));
        }
        batch.tasks[0]
            .preview
            .as_mut()
            .unwrap()
            .at_risk
            .push(WorkAtRisk {
                repo: "repo".into(),
                target: "folder".into(),
                kind: RiskKind::Unreadable,
                count: None,
            });
        batch.start(true, |_| false);
        assert_eq!(batch.selected, 1);
        assert_eq!(batch.next_ready(|id| id.as_str() == "late"), None);
        assert!(batch.is_over());
        assert_eq!((batch.gone(), batch.to_report().count()), (0, 2));
    }

    #[test]
    fn only_what_is_over_is_closed_or_deleted_at_once() {
        for group in Group::ALL {
            let over = matches!(group, Group::Finished | Group::Closed);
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
