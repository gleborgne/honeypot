//! The remarks: what is ticked, where each leads, and what the three buttons do.

use super::*;
use crate::style::AppIcon;

#[test]
fn the_serious_ones_are_ticked_at_first() {
    let shown = Shown::new("agent-review-done");
    let [fr, en] = both(|| shown.opinion(None));
    assert_eq!(fr.by, "Relecteur, Claude Opus, 6 min");
    assert_eq!(en.by, "Reviewer, Claude Opus, 6 min");
    let rows: Vec<_> = fr
        .remarks
        .iter()
        .map(|r| (r.id, r.severity_word.as_str(), r.ticked))
        .collect();
    assert_eq!(
        rows,
        [(1, "grave", true), (2, "moyen", true), (3, "léger", false)]
    );
    assert!(fr.leads());
    let actions = fr.actions.unwrap();
    assert_eq!(actions.fix, "Faire corriger 2 remarques");
    assert_eq!(
        actions.hint,
        "Ces trois gestes portent sur les remarques cochées. La 3 reste ici."
    );
    let actions = en.actions.unwrap();
    assert!(actions.fix.contains('2'), "{}", actions.fix);
    assert!(actions.hint.contains('3'), "{}", actions.hint);
}

/// With nothing ticked, "Review" is the dark button.
#[test]
fn the_count_follows_the_ticks() {
    let shown = Shown::new("agent-review-done");
    let mut ticks = Ticks::of(shown.review(), None);
    ticks.toggle(2);
    let fix = |ticks: &Ticks| both(|| shown.opinion(Some(ticks)).actions.unwrap().fix);
    assert_eq!(fix(&ticks)[0], "Faire corriger 1 remarque");
    ticks.toggle(1);
    assert!(ticks.is_empty());
    let nothing = both(|| shown.opinion(Some(&ticks)));
    assert!(!nothing[0].leads());
    assert_eq!(nothing[0].actions.as_ref().unwrap().fix, "Faire corriger");
    ticks.toggle(3);
    assert_eq!(ticks.ids(), [3]);

    // Another review starts from its own remarks.
    let mut review = shown.review().clone();
    review.execution = "exec-other".into();
    assert_eq!(Ticks::of(&review, Some(&ticks)).ids(), [1, 2]);
}

/// The remark 2 of the review on the screen is not the remark 2 of the next one.
#[test]
fn a_gesture_is_about_the_review_on_the_screen() {
    let mut shown = Shown::new("agent-review-done");
    let mut ticks = Ticks::of(shown.review(), None);
    ticks.toggle(1);
    let on_screen = shown.opinion(Some(&ticks)).actions.unwrap().review;
    let same = Ticks::on_screen(&shown.task, &on_screen, Some(&ticks));
    assert_eq!(same.unwrap().ids(), [2]);

    shown.task.agent_review.as_mut().unwrap().execution = "exec-next".into();
    let other = Ticks::on_screen(&shown.task, &on_screen, Some(&ticks));
    assert_eq!(other, None);
    shown.task.agent_review = None;
    let gone = Ticks::on_screen(&shown.task, &on_screen, Some(&ticks));
    assert_eq!(gone, None);
}

#[test]
fn a_remark_leads_to_its_place_or_to_its_criterion() {
    let mut shown = Shown::new("agent-review-done");
    let remarks = &mut shown.task.agent_review.as_mut().unwrap().remarks;
    remarks[1].place = None;
    remarks[1].criterion = Some(2);
    remarks[2].place = None;
    remarks[2].criterion = None;
    let [fr, en] = both(|| shown.opinion(None).remarks);
    let link = fr[0].link.as_ref().unwrap();
    assert_eq!(link.text, "src/search.ts, ligne 31");
    assert_eq!(
        link.opens,
        RemarkTarget::Code {
            repo: Some("inwink-front".into()),
            path: "src/search.ts".into(),
            line: Some(31)
        }
    );
    assert_eq!(en[0].link.as_ref().unwrap().text, "src/search.ts, line 31");
    let link = fr[1].link.as_ref().unwrap();
    assert_eq!(
        link.text,
        "Critère 2 : La recherche marche par nom et par société"
    );
    assert_eq!(
        (link.icon, &link.opens),
        (AppIcon::Verified, &RemarkTarget::Criterion(2))
    );
    assert_eq!(
        (&fr[2].link, fr[2].unplaced.as_deref()),
        (&None, Some("sans lieu"))
    );
    assert_eq!(en[2].unplaced.as_deref(), Some("no place"));
}

#[test]
fn a_decided_remark_says_what_became_of_it() {
    let shown = Shown::new("agent-review-handled");
    let points = &shown.task.points;
    assert_eq!(points.len(), 2);
    let [fr, en] = both(|| shown.opinion(None));
    assert_eq!((fr.actions.as_ref(), en.actions.as_ref()), (None, None));
    assert!(fr.remarks.iter().all(|r| !r.ticked));
    let became: Vec<_> = fr
        .remarks
        .iter()
        .map(|r| r.became.clone().unwrap())
        .collect();
    assert!(
        became[0].text.starts_with("Point 1, "),
        "{}",
        became[0].text
    );
    assert!(became[0].point.is_some());
    assert_eq!(became[2].text, "Écartée : Traduit avec le lot des textes.");
    assert_eq!(became[2].point, None);
    let dismissed = en.remarks[2].became.as_ref().unwrap();
    assert!(
        dismissed.text.starts_with("Dismissed: "),
        "{}",
        dismissed.text
    );
}

#[test]
fn each_decision_is_said_with_its_count() {
    let decide = |ids: &[u32], action: RemarkAction| {
        let shown = Shown::new("agent-review-done");
        let review = &shown.review().execution;
        let done = shown
            .client
            .decide_remarks(&shown.task.id, review, ids, &action);
        let done = done.unwrap();
        both(|| decided_words(&done, ids.len(), &action))
    };
    assert_eq!(
        decide(&[1, 2], RemarkAction::Fix)[0],
        "2 remarques sont parties en correction."
    );
    assert_eq!(
        decide(&[1], RemarkAction::KeepAsPoints)[0],
        "1 remarque est devenue un point de la tâche."
    );
    let [fr, en] = decide(&[3], RemarkAction::Dismiss { reason: None });
    assert_eq!(fr, "1 remarque écartée.");
    assert!(en.contains("dismissed"), "{en}");
    let shown = Shown::new("agent-review-done");
    let form = both(|| dismiss_form(&Ticks::of(shown.review(), None)));
    assert_eq!(form[0].title, "Écarter 2 remarques");
}
