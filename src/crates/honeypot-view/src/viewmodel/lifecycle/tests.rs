use super::*;
use crate::viewmodel::tests::card;

#[test]
fn the_action_bar_puts_the_likely_next_action_first() {
    use ExecutionStatus::*;
    assert_eq!(primary_action(Interrupted, 0), Some(PrimaryAction::Resume));
    assert_eq!(primary_action(PausedQuota, 0), Some(PrimaryAction::Resume));
    assert_eq!(primary_action(Paused, 2), Some(PrimaryAction::Resume));
    assert_eq!(
        primary_action(WaitingReview, 1),
        Some(PrimaryAction::OpenReview)
    );
    assert_eq!(
        primary_action(WaitingAnswer, 2),
        Some(PrimaryAction::Answer(2))
    );
    assert_eq!(primary_action(Running, 0), None);
    assert_eq!(primary_action(Failed, 0), Some(PrimaryAction::Relaunch));
    assert_eq!(primary_action(Succeeded, 0), Some(PrimaryAction::SeeResult));
    assert!(can_cancel_execution(Interrupted));
    assert!(!can_cancel_execution(Failed));
    assert!(can_cancel_step(Running));
    assert!(!can_cancel_step(Paused));
    assert!(can_edit_task(None));
    assert!(can_edit_task(Some(Failed)));
    assert!(!can_edit_task(Some(Running)));
}

#[test]
fn resume_all_takes_the_stopped_executions() {
    let mut paused = card("a", Some(ExecutionStatus::Paused));
    paused.activity.execution = Some("e-a".into());
    let mut running = card("b", Some(ExecutionStatus::Running));
    running.activity.execution = Some("e-b".into());
    let mut quota = card("c", Some(ExecutionStatus::PausedQuota));
    quota.activity.execution = Some("e-c".into());
    let failed = card("d", Some(ExecutionStatus::Failed));
    let ids = resumable(&[&paused, &running, &quota, &failed]);
    assert_eq!(
        ids,
        [
            honeypot_core::ExecutionId::from("e-a"),
            honeypot_core::ExecutionId::from("e-c")
        ]
    );
}
