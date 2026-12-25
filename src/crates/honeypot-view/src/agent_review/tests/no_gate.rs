//! The review of a run that ended well without asking the human anything: nothing waits, and what
//! the reviewer said, or why it failed, must still be read.

use honeypot_core::ExecutionStatus;

use super::*;

/// The run ended, and the review of it started by itself.
fn ended(screen: &str) -> Shown {
    let mut shown = Shown::new(screen);
    shown.inbox.clear();
    shown.task.status = Some(ExecutionStatus::Succeeded);
    shown.task.column = KanbanColumn::Done;
    let review = shown.task.agent_review.as_mut().unwrap();
    review.request = None;
    shown.task.latest_execution = Some(review.reviewed.clone());
    shown
}

#[test]
fn a_clean_review_is_read_when_no_gate_waited() {
    let shown = ended("agent-review-nothing");
    let opinion = shown.opinion(None);
    assert!(opinion.summary.is_some());
    assert_eq!(opinion.before, None);
    // The task is over: it does not ask for the human.
    assert_ne!(shown.group(), Group::YourTurn);
    let entry = review_entry(&shown.task, None, None, shown.now);
    assert!(entry.unwrap().opinion.is_some());
}

#[test]
fn a_failure_is_said_when_no_gate_waited() {
    let shown = ended("agent-review-failed");
    assert_eq!(shown.pane(None), Some(ReviewPane::Failed));
    let [fr, en] = shown.head();
    assert!(fr.1.contains("La revue a échoué : "), "{fr:?}");
    assert!(en.1.contains("The review failed: "), "{en:?}");
    assert!(shown.on(|row, scene| task_head(row, scene).alert));
}

#[test]
fn the_review_of_an_older_run_is_not_shown() {
    for screen in ["agent-review-nothing", "agent-review-failed"] {
        let mut shown = ended(screen);
        shown.task.latest_execution = Some("exec-after".into());
        assert_eq!(shown.pane(None), None, "{screen}");
        let mut shown = ended(screen);
        shown.task.status = Some(ExecutionStatus::Running);
        assert_eq!(shown.pane(None), None, "{screen}");
    }
}
