//! A reviewer that says no: its opinion counts, with remarks or without any, and only for the work
//! it read.

use honeypot_client::mock::MockGuide;
use honeypot_client::{DecisionBody, GuideClient, PointsClient};
use honeypot_core::agent_review::{ReviewOpinion, ReviewedCriterion};

use super::*;
use crate::review::{Foot, Review, ReviewerWords, Writing, column, foot};

/// It refuses one criterion and gives no remark.
fn refused() -> Shown {
    let mut shown = Shown::new("agent-review-nothing");
    let review = shown.task.agent_review.as_mut().unwrap();
    review.opinion = Some(ReviewOpinion::ChangesRequested);
    review.criteria = vec![ReviewedCriterion {
        id: 1,
        passed: false,
        note: Some("La seconde page est vide.".into()),
    }];
    shown
}

#[test]
fn a_refusal_without_remark_is_not_a_clean_review() {
    let shown = refused();
    assert_eq!(
        shown.says(),
        pair(
            "À relire, la revue demande des corrections",
            "To review, the reviewer asks for changes"
        )
    );
    let line = in_guided_review(&shown.task, shown.gate()).unwrap();
    assert!(!line.good);
    let [fr, en] = both(|| shown.opinion(None));
    assert!(
        fr.summary
            .unwrap()
            .ends_with("Relecteur demande des corrections.")
    );
    let [failed] = fr.failed.as_slice() else {
        panic!("{:?}", fr.failed);
    };
    assert_eq!(
        failed.text,
        "Critère 1 : La page montre tous les intervenants"
    );
    assert_eq!(failed.note.as_deref(), Some("La seconde page est vide."));
    assert_eq!(en.failed[0].said, "Not met, according to Reviewer");
}

/// The guided review of the demo, whose task has the review of `shown`, of `request`.
fn guided(shown: &Shown, of_this: bool) -> [(Foot, Option<ReviewerWords>); 2] {
    let client = MockClient::new().with_guide(MockGuide::Approve);
    let mut inbox = client.inbox().unwrap().into_iter();
    let asked = inbox.find(|d| d.task.as_str() == "t-menu").unwrap();
    assert!(matches!(asked.body, DecisionBody::DiffReview { .. }));
    let guide = client
        .review_guide(&asked.execution, Some(&asked.id))
        .unwrap();
    let mut task = client.board_task(&asked.task).unwrap();
    let mut review = shown.task.agent_review.clone().unwrap();
    review.request = Some(match of_this {
        true => asked.id.clone(),
        false => "req-before".into(),
    });
    task.agent_review = Some(review);
    let writing = Writing::open(&guide, client.review_draft(&asked.task).unwrap());
    let documents = Default::default();
    both(|| {
        let review = Review {
            guide: &guide,
            task: &task,
            writing: &writing,
            code: None,
            verdict: None,
            documents: &documents,
            rollback: false,
            narrow: false,
            now: shown.now,
        };
        let batch = column(&review).batch;
        (foot(&review), batch.and_then(|batch| batch.reviewer))
    })
}

#[test]
fn approving_goes_against_a_reviewer_that_refuses() {
    let [(fr, _), (en, _)] = guided(&refused(), true);
    assert!(fr.approve_anyway);
    assert_eq!(fr.approve.label, "Approuver quand même");
    let notice = fr.notice.unwrap();
    assert!(notice.starts_with("À corriger : Critère 1"), "{notice}");
    assert!(en.notice.unwrap().starts_with("To fix: Criterion 1"));

    let [(fr, line), _] = guided(&Shown::new("agent-review-done"), true);
    assert_eq!(
        fr.notice.unwrap(),
        "À corriger : La recherche oublie les accents"
    );
    assert!(!line.unwrap().good);

    let [(fr, line), _] = guided(&Shown::new("agent-review-nothing"), true);
    assert!(!fr.approve_anyway && line.unwrap().good);
    assert_eq!(fr.notice, None);
}

/// It read the work before the corrections: it says nothing of this one.
#[test]
fn an_older_review_is_not_the_opinion_of_this_work() {
    for screen in ["agent-review-nothing", "agent-review-done"] {
        let [(fr, line), (en, _)] = guided(&Shown::new(screen), false);
        assert_eq!(line, None, "{screen}");
        assert!(!fr.approve_anyway, "{screen}");
        assert_eq!(
            fr.notice.as_deref(),
            Some("Aucun agent n'a relu ce travail.")
        );
        assert_eq!(en.notice.as_deref(), Some("No agent reviewed this work."));
    }
    let mut shown = Shown::new("agent-review-done");
    shown.task.agent_review.as_mut().unwrap().request = Some("req-before".into());
    let [fr, _] = both(|| {
        let entry = review_entry(&shown.task, None, shown.gate(), shown.now);
        entry.unwrap().opinion.unwrap()
    });
    assert!(fr.ends_with("Cette revue date d'avant la dernière correction."));
}

/// The human decided each remark: nothing is left to fix.
#[test]
fn a_decided_review_no_longer_stands_against() {
    let [(fr, _), _] = guided(&Shown::new("agent-review-handled"), true);
    assert!(!fr.approve_anyway);
    assert_eq!(fr.notice, None);
}
