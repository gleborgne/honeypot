//! What "Handle all" goes through, in the order of the PC: first what holds up a task, a task that
//! stopped without a request included, then what holds up nothing.

use honeypot_client::Decision;
use honeypot_core::ExecutionStatus;
use honeypot_view::board::{Board, Group, Row, Scene, needs_you};
use honeypot_view::decision_queue::{Key, pending};

use super::board::{card, project_of, said};
use super::task::allows;
use crate::caller::Pc;
use crate::dto::{ControlKind, RequestCard, StoppedCard, StoppedKind, TurnView};

#[derive(Default)]
pub(super) struct Turns {
    pub turns: Vec<TurnView>,
    pub requests: Vec<RequestCard>,
    pub stopped: Vec<StoppedCard>,
}

pub(super) fn of(pc: &Pc<'_>, board: &Board, scene: &Scene<'_>) -> Turns {
    let mut found = Turns::default();
    let inbox = scene.inbox;
    for item in pending(board, inbox, pc.now) {
        let request = match &item.key {
            Key::Request { run, request } => {
                (inbox.iter()).find(|d| &d.id == request && &d.execution == run)
            }
            Key::Recovery { .. } => None,
        };
        let row = board.find(&item.task);
        if request.is_some_and(|decision| found.ask(pc, decision, row, true)) {
            continue;
        }
        // Nothing a phone answers: the task is not left out for that.
        if let Some(row) = row {
            found.stop(pc, row, scene);
        }
    }
    let aside = (Group::ALL.into_iter())
        .filter(|group| !matches!(group, Group::YourTurn | Group::Snoozed | Group::Closed))
        .flat_map(|group| board.rows(group));
    for row in aside {
        for decision in inbox.iter().filter(|asked| asked.task == row.task.id) {
            if needs_you(decision, pc.now) {
                found.ask(pc, decision, Some(row), false);
            }
        }
    }
    found
}

impl Turns {
    /// `false`: a phone does not answer it.
    fn ask(&mut self, pc: &Pc<'_>, decision: &Decision, row: Option<&Row>, holds: bool) -> bool {
        let Some(card) = card(pc, decision, row) else {
            return false;
        };
        self.turns.push(TurnView {
            task: card.task.clone(),
            request: Some(card.id.clone()),
            holds,
        });
        self.requests.push(card);
        true
    }

    fn stop(&mut self, pc: &Pc<'_>, row: &Row, scene: &Scene<'_>) {
        let card = stopped_card(pc, row, scene);
        if self.turns.iter().any(|turn| turn.task == card.task) {
            return;
        }
        self.turns.push(TurnView {
            task: card.task.clone(),
            request: None,
            holds: true,
        });
        self.stopped.push(card);
    }
}

fn stopped_card(pc: &Pc<'_>, row: &Row, scene: &Scene<'_>) -> StoppedCard {
    let task = &row.task;
    StoppedCard {
        task: task.id.to_string(),
        title: task.title.clone(),
        project: project_of(task),
        kind: match task.status {
            Some(ExecutionStatus::Failed) => StoppedKind::Failed,
            Some(ExecutionStatus::Interrupted | ExecutionStatus::Paused) => {
                StoppedKind::Interrupted
            }
            _ => StoppedKind::Look,
        },
        sentence: said(pc, row, scene).1,
        when: row.when.clone(),
        execution: task.latest_execution.as_ref().map(ToString::to_string),
        can_resume: task.latest_execution.is_some()
            && (task.status).is_some_and(|status| allows(ControlKind::Resume, status)),
    }
}
