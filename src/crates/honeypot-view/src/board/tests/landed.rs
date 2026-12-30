//! A work already in the main branch waits for nobody, and its task stays open.

use honeypot_client::{VerdictKind, VerdictView};

use super::sample::*;
use super::*;

fn review(verdict: Option<VerdictView>) -> DecisionBody {
    DecisionBody::DiffReview {
        summary: "Le menu marche au clavier".into(),
        files: 3,
        last_step: true,
        unchanged: false,
        verdict,
    }
}

fn merged() -> One {
    let mut one = One::running().idle(ExecutionStatus::WaitingReview);
    one.glance().landed = Some("main".into());
    one
}

#[test]
fn a_merged_work_is_no_longer_to_read() {
    let mut one = merged().asks(review(None));
    assert_eq!(one.says(), ["Déjà dans main.", "Already in main."]);
    let head = one.both(|row, scene| task_head(row, scene).title);
    assert_eq!(head, ["Déjà dans main", "Already in main"]);
    one.on(|row, _| {
        assert_eq!(row.group, Group::Finished);
        assert!(row.decision.is_none() && row.task.closed_at.is_none());
        assert_eq!(head_tone(row), HeadTone::Quiet);
    });
    // The same work, not merged.
    one.glance().landed = None;
    one.on(|row, _| assert_eq!(row.group, Group::YourTurn));
}

#[test]
fn what_else_waits_still_comes_first() {
    let asks = merged()
        .asks(review(None))
        .asks(question("Quelle couleur ?"));
    asks.on(|row, _| {
        assert_eq!((row.group, row.landed), (Group::YourTurn, false));
        assert_eq!(row.to_decide(), 1);
    });
    let refused = VerdictView {
        kind: VerdictKind::ChangesRequested,
        agent: "rev".into(),
        points: vec!["Trop lent".into()],
        criteria: Vec::new(),
    };
    let refused = merged().asks(review(Some(refused)));
    refused.on(|row, _| assert_eq!(row.group, Group::YourTurn));
    // An agent works again.
    let mut works = One::running();
    works.glance().landed = Some("main".into());
    works.on(|row, _| assert_eq!(row.group, Group::Moving));
}
