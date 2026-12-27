//! The tasks taken out of "Moving without you".

use honeypot_client::DecisionBody;
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::WaitReason;

use super::sample::{One, waits};
use super::{data, view};
use crate::board::{Group, needs_watch};

fn watched(one: &One) -> bool {
    one.on(|row, _| needs_watch(row))
}

fn question() -> DecisionBody {
    let asked = data().inbox.into_iter().map(|decision| decision.body);
    let mut questions = asked.filter(|body| matches!(body, DecisionBody::Question { .. }));
    questions.next().expect("a question in the demo")
}

#[test]
fn a_task_that_goes_well_is_not_watched() {
    assert!(!watched(&One::running()));
    assert!(!watched(&One::running().idle(ExecutionStatus::Queued)));
}

#[test]
fn a_question_beside_the_work_or_no_credit_is_watched() {
    let asks = One::running().asks(question());
    assert!(asks.on(|row, _| row.group == Group::Moving));
    assert!(watched(&asks));
    assert!(watched(&One::running().idle(ExecutionStatus::PausedQuota)));
    let mut out = One::running();
    let helper = waits("helper", "Helper", WaitReason::Quota);
    out.glance().agents.push(helper);
    assert!(watched(&out));
}

#[test]
fn what_waits_for_the_human_is_not_shown_twice() {
    let held = One::running().idle(ExecutionStatus::WaitingAnswer);
    let held = held.asks(question());
    assert!(held.on(|row, _| row.group == Group::YourTurn));
    assert!(!watched(&held));
}

#[test]
fn the_watched_tasks_leave_their_group_and_no_other_one() {
    let board = view(&data(), None);
    let (watched, rest) = (board.watched(), board.clone().without_watched());
    assert!(!watched.is_empty());
    assert!(
        rest.moving
            .iter()
            .chain(&rest.waiting)
            .all(|r| !needs_watch(r))
    );
    assert_eq!(rest.open() + watched.len(), board.open());
    assert_eq!(rest.your_turn, board.your_turn);
}
