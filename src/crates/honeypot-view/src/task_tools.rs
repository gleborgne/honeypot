//! The icons in the head of the preview of a task, the same on the Board and in the Thread: the
//! answers it takes on the spot, then what can be done on it.

use crate::board::{Group, Row, changed_nothing};
use crate::request_summary::irreversible;
use crate::row_actions::{RowAction, actions_of_row};
use crate::team::team_sentence;
use crate::thread::report_offer;
use crate::viewmodel::{Choice, TaskState, decision_choices};
use honeypot_client::{Decision, DecisionBody};

/// The longest option of a question that still fits a button.
const SHORT_OPTION: usize = 28;
/// The most options with a button; the others are read in the task.
const OPTIONS: usize = 2;

/// An answer given without opening the task first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Opens this document.
    ReadReport(String),
    /// To the request of the task.
    Choose(Choice),
    /// Opens the changes, when no request asks for it.
    Review,
    /// Takes a stopped run up again.
    Resume,
    /// The same, after a failure.
    Retry,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TaskTools {
    pub answers: Vec<Answer>,
    /// The options of a question: no icon says them, they keep their words.
    pub options: Vec<String>,
    pub actions: Vec<RowAction>,
}

/// What only opens the task is left out: the button that opens it is always there.
pub fn task_tools(row: &Row) -> TaskTools {
    let (mut answers, mut options) = (Vec::new(), Vec::new());
    if row.group == Group::YourTurn {
        match &row.decision {
            Some(decision) => {
                answers.extend(to_request(row, decision).into_iter().map(Answer::Choose));
                options = options_of(row, decision);
            }
            None => answers.extend(without_request(row)),
        }
        // Read before the review: nobody approves a work they know nothing of.
        if let Some(report) = report_offer(&row.task, row.decision.as_ref()) {
            let place = if report.first { 0 } else { answers.len() };
            answers.insert(place, Answer::ReadReport(report.document.to_owned()));
        }
    }
    let mut actions = actions_of_row(row);
    if answers.contains(&Answer::Resume) {
        actions.retain(|action| *action != RowAction::Resume);
    }
    TaskTools {
        answers,
        options,
        actions,
    }
}

fn to_request(row: &Row, decision: &Decision) -> Vec<Choice> {
    // Its choices need more than a preview says.
    if team_sentence(&row.task, decision).is_some() {
        return Vec::new();
    }
    match &decision.body {
        // Read whole before anybody allows it.
        body if cannot_be_undone(body) => Vec::new(),
        DecisionBody::Permission { .. } => vec![Choice::AllowOnce, Choice::Deny],
        DecisionBody::DiffReview { .. } => decision_choices(&decision.body),
        DecisionBody::StepFailure { .. } => vec![Choice::Retry],
        DecisionBody::Question { .. }
        | DecisionBody::PlanReview { .. }
        | DecisionBody::TaskProposal { .. }
        | DecisionBody::StuckAlert { .. } => Vec::new(),
    }
}

fn options_of(row: &Row, decision: &Decision) -> Vec<String> {
    match &decision.body {
        DecisionBody::Question { options, .. }
            if are_short(options) && team_sentence(&row.task, decision).is_none() =>
        {
            options.iter().take(OPTIONS).cloned().collect()
        }
        _ => Vec::new(),
    }
}

fn without_request(row: &Row) -> Option<Answer> {
    match TaskState::of_status(row.task.status, false) {
        TaskState::Review if changed_nothing(&row.task) => None,
        TaskState::Review => Some(Answer::Review),
        TaskState::Failed if row.task.latest_execution.is_some() => Some(Answer::Retry),
        TaskState::Interrupted if row.task.latest_execution.is_some() => Some(Answer::Resume),
        _ => None,
    }
}

pub fn are_short(options: &[String]) -> bool {
    let short = |o: &String| o.chars().count() <= SHORT_OPTION && !o.contains('\n');
    !options.is_empty() && options.iter().all(short)
}

/// No checkpoint brings back what this request would do.
pub fn cannot_be_undone(body: &DecisionBody) -> bool {
    matches!(body, DecisionBody::Permission { tool, input, .. } if irreversible(tool, input))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::board;
    use honeypot_client::ServiceClient;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::ExecutionStatus;

    fn rows() -> Vec<Row> {
        let mock = MockClient::new();
        let (tasks, cards) = (mock.board().unwrap(), mock.kanban().unwrap());
        let inbox = mock.inbox().unwrap();
        let board = board(&tasks, &cards, &inbox, None, jiff::Timestamp::now());
        let groups = Group::ALL.into_iter();
        groups.flat_map(|g| board.rows(g).to_vec()).collect()
    }

    fn asked(is: impl Fn(&DecisionBody) -> bool) -> Row {
        let found = rows().into_iter().find(|row| {
            row.group == Group::YourTurn && row.decision.as_ref().is_some_and(|d| is(&d.body))
        });
        found.unwrap()
    }

    #[test]
    fn every_task_keeps_the_actions_of_its_row() {
        for row in rows() {
            let tools = task_tools(&row);
            if !tools.answers.contains(&Answer::Resume) {
                assert_eq!(tools.actions, actions_of_row(&row), "{}", row.task.title);
            }
            if row.group != Group::YourTurn {
                assert_eq!((tools.answers, tools.options), (vec![], vec![]));
            }
        }
    }

    #[test]
    fn a_permission_is_answered_unless_it_cannot_be_undone() {
        let mut row = asked(|body| matches!(body, DecisionBody::Permission { .. }));
        let command = |row: &mut Row, command: &str| {
            let decision = row.decision.as_mut().unwrap();
            if let DecisionBody::Permission { tool, input, .. } = &mut decision.body {
                *tool = "Bash".into();
                *input = serde_json::json!({ "command": command });
            }
        };
        command(&mut row, "cargo test");
        let choices = [Choice::AllowOnce, Choice::Deny].map(Answer::Choose);
        assert_eq!(task_tools(&row).answers, choices);
        command(&mut row, "git push --force");
        assert_eq!(task_tools(&row).answers, []);
    }

    #[test]
    fn only_short_options_get_a_button() {
        let mut row = asked(|body| matches!(body, DecisionBody::Question { .. }));
        let offer = |row: &mut Row, all: &[&str]| {
            let decision = row.decision.as_mut().unwrap();
            if let DecisionBody::Question { options, .. } = &mut decision.body {
                *options = all.iter().map(|o| o.to_string()).collect();
            }
        };
        offer(&mut row, &["Yes", "No", "Later"]);
        assert_eq!(task_tools(&row).options, ["Yes", "No"]);
        offer(
            &mut row,
            &["Yes", "No, because it would break the old clients"],
        );
        assert_eq!(task_tools(&row).options, [""; 0]);
    }

    #[test]
    fn a_stopped_task_has_one_button_to_go_on() {
        let mut row = rows()
            .into_iter()
            .find(|row| row.task.latest_execution.is_some())
            .unwrap();
        (row.group, row.decision) = (Group::YourTurn, None);
        (row.task.closed_at, row.task.agents) = (None, 0);
        row.task.status = Some(ExecutionStatus::Interrupted);
        let tools = task_tools(&row);
        assert_eq!(tools.answers, [Answer::Resume]);
        assert!(!tools.actions.contains(&RowAction::Resume));
        // After a failure: the same run again, or a new one.
        row.task.status = Some(ExecutionStatus::Failed);
        let tools = task_tools(&row);
        assert_eq!(tools.answers, [Answer::Retry]);
        assert!(tools.actions.contains(&RowAction::Relaunch));
    }
}
