//! A task can have several runs that wait: the review goes with the one it read.

use super::*;

/// Another run of the task waits too, and comes first in the inbox.
fn two_gates() -> (Shown, RequestId) {
    let mut shown = Shown::new("agent-review-done");
    let read = shown.gate().expect("the gate").clone();
    let gate = shown.inbox.iter().find(|d| d.id == read);
    let mut other = gate.expect("its decision").clone();
    other.id = "other-gate".into();
    other.execution = "other-run".into();
    shown.inbox.insert(0, other);
    assert_eq!(shown.gate(), Some(&"other-gate".into()));
    (shown, read)
}

#[test]
fn the_review_goes_with_the_run_it_read() {
    let (mut shown, read) = two_gates();
    let of = |shown: &Shown| gate_reviewed(&shown.task, &shown.inbox, Some(&shown.offer)).cloned();
    assert_eq!(of(&shown), Some(read.clone()));
    // Nothing was read yet: the run the service would read.
    let run = shown.task.agent_review.take().unwrap().reviewed.clone();
    shown.offer.reviewed = Some(run);
    assert_eq!(of(&shown), Some(read));
    // That run no longer waits.
    shown.inbox.truncate(1);
    assert_eq!(of(&shown), Some("other-gate".into()));
}
