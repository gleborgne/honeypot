//! The review on the phone, in both languages.

use super::*;

fn entry(shown: &Shown) -> [Option<ReviewEntry>; 2] {
    both(|| review_entry(&shown.task, Some(&shown.offer), shown.gate(), shown.now))
}

#[test]
fn a_running_review_is_one_line_with_its_stop() {
    let shown = Shown::new("agent-review-running");
    let bars = both(|| running_bar(&shown.task, shown.now));
    assert_eq!(
        bars.map(Option::unwrap),
        pair(
            "Revue en cours · Relecteur, 3 min",
            "Review in progress · Reviewer, 3 min"
        )
    );
    let [fr, _] = entry(&shown).map(Option::unwrap);
    assert_eq!(fr.stop, "Arrêter la revue");
    assert_eq!((fr.failed, fr.opinion, fr.ask), (None, None, None));
}

#[test]
fn the_page_of_the_task_says_where_the_review_stands() {
    let [fr, en] = entry(&Shown::new("agent-review-ask")).map(Option::unwrap);
    assert_eq!(fr.ask.unwrap().label, "Demander une revue");
    assert!(en.ask.unwrap().again.is_none());

    let [fr, _] = entry(&Shown::new("agent-review-failed")).map(Option::unwrap);
    assert!(fr.failed.unwrap().starts_with("La revue a échoué : "));
    let again = fr.ask.unwrap();
    assert_eq!(again.label, "Relancer la revue");
    assert!(again.again.is_some());
    assert_eq!(fr.running, None);

    let [fr, _] = entry(&Shown::new("agent-review-done")).map(Option::unwrap);
    assert!(fr.opinion.unwrap().contains("3 remarques"));
    assert_eq!(fr.failed, None);
}

#[test]
fn an_older_service_offers_no_review() {
    let shown = Shown::new("agent-review-ask");
    let entry = review_entry(&shown.task, None, shown.gate(), shown.now);
    assert_eq!(entry, None);
}

#[test]
fn the_words_follow_the_ticks() {
    let shown = Shown::new("agent-review-done");
    let [fr, en] = both(|| tick_words(&shown.task, shown.review())).map(Option::unwrap);
    assert_eq!(fr.fix.len(), 4);
    assert_eq!(fr.fix[2], "Faire corriger 2 remarques");
    assert_eq!(en.fix[1], "Have 1 remark fixed");
    assert_eq!(fr.hints[2], "Dev reçoit les remarques cochées.");
    assert_eq!(
        fr.hints[1],
        "Dev reçoit la remarque cochée. 2 remarques restent ici."
    );
    let stays: Vec<&str> = fr.stays.iter().map(|(_, words)| &**words).collect();
    assert_eq!(
        stays,
        [
            "La première reste ici.",
            "Une remarque reste ici.",
            "La dernière reste ici."
        ]
    );
    let handled = Shown::new("agent-review-handled");
    assert_eq!(tick_words(&handled.task, handled.review()), None);
}
