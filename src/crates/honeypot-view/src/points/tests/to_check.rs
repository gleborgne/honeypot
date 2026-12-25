//! The points to review across the tasks.

use honeypot_client::board::BoardClient;
use honeypot_client::mock::MockClient;

use super::sample::*;
use crate::points::*;

#[test]
fn only_open_tasks_with_an_answer_show_up() {
    let mut closed = every_state();
    closed.closed_at = Some(noon());
    let tasks = [every_state(), task(vec![point(1, "Un")]), closed];
    let [fr, en] = both(|| to_check(&tasks, noon()));
    assert_eq!((fr.count, fr.tasks.len()), (1, 1));
    assert_eq!(
        (&*fr.title, &*en.title),
        ("1 point à vérifier", "1 point to review")
    );
    assert_eq!((&*fr.all, &*en.all), ("Tout afficher", "Show everything"));
    let card = &fr.tasks[0];
    assert_eq!((&*card.title, &*card.count), ("Menu sur mobile", "1 point"));
    assert_eq!(card.rows[0].number, Some(11));
    assert!(card.rows[0].gestures.offers(PointGesture::Good));
}

#[test]
fn nothing_left_says_so() {
    let titles = both(|| to_check(&[], noon()).title);
    assert_eq!(titles, ["Tout est vérifié", "Everything is reviewed"]);
}

/// The number of the filter is the one of its list.
#[test]
fn the_board_counts_the_same_points() {
    let tasks = MockClient::new().board().unwrap();
    let open = tasks.iter().filter(|t| t.closed_at.is_none());
    let counted: u32 = open.map(|t| t.glance.points.to_check).sum();
    let shown = to_check(&tasks, jiff::Timestamp::now()).count;
    assert!(shown > 5);
    assert_eq!(shown, counted as usize);
}
