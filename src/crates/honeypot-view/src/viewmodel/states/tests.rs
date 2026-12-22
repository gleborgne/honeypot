use super::*;
use crate::palette as theme;

#[test]
fn one_function_maps_a_state_to_its_family_and_color() {
    let state = |status, waits_slot| TaskState::of_status(Some(status), waits_slot);
    assert_eq!(TaskState::of_status(None, false), TaskState::Todo);
    // Queued, or running with every agent waiting for a harness slot: not running.
    let queued = state(ExecutionStatus::Queued, false);
    assert_eq!(queued, TaskState::WaitingSlot);
    let held = state(ExecutionStatus::Running, true);
    assert_eq!(held, TaskState::WaitingSlot);
    assert_eq!(TaskState::WaitingSlot.family(), StateFamily::Waiting);

    let running = state(ExecutionStatus::Running, false);
    assert_eq!(running, TaskState::Running);
    assert_eq!(running.family().color(), theme::RUNNING);

    let asked = state(ExecutionStatus::WaitingAnswer, false);
    assert_eq!(asked, TaskState::Answer);
    assert_eq!(asked.family().color(), theme::ACCENT);

    assert_eq!(StateFamily::Done.color(), theme::SUCCESS);
    assert_eq!(StateFamily::Waiting.color(), theme::TEXT_SUBTLE);
    assert_eq!(StateFamily::Problem.color(), theme::DANGER);
    assert_eq!(TaskState::Failed.family(), StateFamily::Problem);
    assert_eq!(TaskState::Interrupted.family(), StateFamily::Problem);
    // The status chips tell a queued execution from a running one.
    assert_ne!(
        status_colors(ExecutionStatus::Queued),
        status_colors(ExecutionStatus::Running)
    );
}
