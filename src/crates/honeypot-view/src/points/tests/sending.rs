//! The band, the four ways, and what leaves by itself.

use std::collections::HashSet;

use honeypot_client::board::BoardTask;
use honeypot_client::points::{PointsRoute, When};
use honeypot_core::projection::WaitReason;
use honeypot_core::projection::{PointState, TaskPoint};
use honeypot_core::{ExecutionStatus, PointPromise};

use super::sample::*;
use crate::points::*;

fn checked(ids: &[u64]) -> HashSet<u64> {
    ids.iter().copied().collect()
}

#[test]
fn the_band_names_the_points_who_gets_them_and_when() {
    let task = every_state();
    let route = route(When::Now);
    let [fr, en] = both(|| band(&task, &checked(&[17, 13]), Some(&route)).unwrap());
    assert_eq!(fr.ids, [13, 17]);
    assert_eq!(
        [&*fr.count, &*en.count],
        ["2 points cochés", "2 points ticked"]
    );
    assert_eq!(
        fr.detail,
        "13 et 17. Dev les reçoit à la fin de son action en cours."
    );
    assert_eq!(
        en.full_detail,
        "Points 13 and 17. Dev gets them when its current action ends."
    );
    assert_eq!((&*fr.button, &*en.button), ("Envoyer à Dev", "Send to Dev"));
    assert_eq!(fr.full_button, "Envoyer 2 points à Dev");
    assert_eq!(fr.way, Way::Agent(dev()));
    let choices: Vec<_> = (fr.choices.iter())
        .map(|c| format!("{} | {}", c.label, c.detail))
        .collect();
    assert_eq!(
        choices,
        [
            "Envoyer maintenant | Dev les reçoit à la fin de son action en cours",
            "Au prochain lot | Partent avec ta prochaine demande",
            "Avec ma relecture | Partent si tu demandes des corrections",
            "Nouvelle tâche | Une tâche à part, liée à celle-ci",
        ]
    );
}

#[test]
fn a_new_point_says_who_would_get_it() {
    let task = every_state();
    let [fr, en] = both(|| send_note(&task, &route(When::EndOfTurn)));
    assert_eq!((&*fr.0, &*en.0), ("Envoyer à Dev", "Send to Dev"));
    // The same words as in the list of the points.
    let band = both(|| band(&task, &checked(&[12]), Some(&route(When::EndOfTurn))).unwrap());
    assert!(band[0].full_detail.ends_with(&fr.1) && band[1].full_detail.ends_with(&en.1));
}

#[test]
fn the_moment_follows_the_agent() {
    let mut task = every_state();
    let detail = |task: &_, when| {
        let route = route(when);
        both(|| band(task, &checked(&[12]), Some(&route)).unwrap().detail)
    };
    assert_eq!(
        detail(&task, When::EndOfTurn)[0],
        "12. Dev le reçoit à la fin de son tour."
    );
    task.glance.agents[0].wait = Some(WaitReason::Message);
    assert_eq!(
        detail(&task, When::Now),
        [
            "12. Dev le reçoit tout de suite.",
            "12. Dev gets it at once."
        ]
    );
}

#[test]
fn nobody_at_work_means_a_launch() {
    let mut task = every_state();
    task.glance.agents.clear();
    task.status = Some(ExecutionStatus::Succeeded);
    let of = |task: &_, ids: &[u64]| both(|| band(task, &checked(ids), None).unwrap());
    let [fr, en] = of(&task, &[12, 17]);
    assert_eq!(
        (&*fr.button, &*en.button),
        ("Lancer avec 2 points", "Launch with 2 points")
    );
    assert_eq!((&fr.full_button, fr.way), (&fr.button, Way::Launch));
    assert_eq!(of(&task, &[12])[0].button, "Lancer avec 1 point");
    // A review waits: its answer starts the agent again, a launch would not.
    task.status = Some(ExecutionStatus::WaitingReview);
    let [fr, _] = of(&task, &[12]);
    assert_eq!(fr.button, "Avec ma relecture");
    assert_eq!(fr.way, Way::Promise(PointPromise::Review));
    assert_eq!(fr.detail, "12. Part si tu demandes des corrections.");
    let ways: Vec<_> = fr.choices.into_iter().map(|c| c.way).collect();
    assert_eq!(
        ways,
        [
            Way::Promise(PointPromise::Review),
            Way::Promise(PointPromise::NextBatch),
            Way::NewTask
        ]
    );
}

#[test]
fn a_message_that_gives_points_says_them_as_the_human_knows_them() {
    let mut menu = TaskPoint::new(4, noon(), "The menu stays open\nOn a phone.", false);
    menu.number = 1;
    let mut picture = TaskPoint::new(5, noon(), "![capture](files/a.png)", false);
    picture.number = 2;
    let text = honeypot_core::projection::points_for_agent(&[&menu, &picture]);
    let [fr, en] = both(|| human_words(&text));
    assert_eq!(fr, "Point 1 : The menu stays open\nPoint 2");
    assert_eq!(en, "Point 1: The menu stays open\nPoint 2");
    let [with_words, _] = both(|| human_words(&format!("Hello\n\n{text}")));
    assert_eq!(with_words, format!("Hello\n\n{fr}"));
    assert_eq!(human_words(" Just words\n"), "Just words");
}

#[test]
fn a_run_stopped_half_way_is_never_launched_again() {
    let mut task = every_state();
    task.glance.agents.clear();
    for status in [
        ExecutionStatus::Interrupted,
        ExecutionStatus::Paused,
        ExecutionStatus::PausedQuota,
    ] {
        task.status = Some(status);
        let [fr, en] = both(|| band(&task, &checked(&[12, 17]), None).unwrap());
        assert_eq!(
            (&*fr.button, &*en.full_button),
            ("Au prochain lot", "With the next batch")
        );
        assert_eq!(fr.detail, "12 et 17. Partent avec ta prochaine demande.");
        assert_eq!(fr.way, Way::Promise(PointPromise::NextBatch));
        assert!(fr.choices.iter().all(|choice| choice.way != Way::Launch));
        assert_eq!(fr.choices.len(), 3);
    }
    task.status = Some(ExecutionStatus::Failed);
    let over = band(&task, &checked(&[12]), None).unwrap();
    assert_eq!(over.way, Way::Launch);
}

#[test]
fn no_band_without_a_point_that_can_leave() {
    let mut task = every_state();
    assert_eq!(band(&task, &checked(&[]), None), None);
    // Ticked, then taken by an agent.
    assert_eq!(band(&task, &checked(&[11, 14, 15, 18]), None), None);
    task.closed_at = Some(noon());
    assert!(band(&task, &checked(&[12]), None).is_some());
}

#[test]
fn a_sending_is_undone_only_while_nothing_read_it() {
    let end = both(|| sent(&[12, 17], &route(When::EndOfTurn)));
    assert_eq!(end[0].text, "2 points envoyés à Dev");
    let undo = end[1].undo.clone().unwrap();
    assert_eq!(undo.call, Undoing::TakeBack(vec![12, 17]));
    assert_eq!(undo.undone, "The points are available again");
    let mut unnamed = route(When::EndOfTurn);
    unnamed.to.label = "dev-1".into();
    let end = both(|| sent(&[12, 17], &unnamed));
    assert_eq!(end[0].text, "2 points envoyés à Dev");
    let now = both(|| sent(&[12], &route(When::Now)));
    assert_eq!(
        (&*now[0].text, &now[0].undo),
        ("1 point envoyé à Dev", &None)
    );

    let [fr, en] = both(|| promised(None, &[16], PointPromise::NextBatch));
    assert_eq!(fr.text, "1 point partira au prochain lot");
    assert_eq!(en.text, "1 point will leave with the next batch");
    assert_eq!(
        fr.undo.unwrap().call,
        Undoing::Promise(vec![(vec![16], None)])
    );
}

#[test]
fn a_promise_leaves_at_its_moment_whatever_is_ticked() {
    let mut task = every_state();
    let (review, launch) = (PointPromise::Review, PointPromise::NextBatch);
    assert_eq!(selected(&task, &checked(&[]), launch), [12, 13, 17]);
    assert_eq!(selected(&task, &checked(&[12, 16]), review), [13, 16, 17]);
    assert_eq!(both(|| also_leaving(&task, launch)), [None, None]);
    let also = both(|| also_leaving(&task, review).unwrap());
    assert_eq!(
        (&*also[0].title, &*also[1].title),
        ("Partent aussi", "Also leaving")
    );
    assert_eq!(also[0].text, "Point 16, gardé pour ta relecture");
    task.points[6].point.promised = Some(review);
    let also = both(|| also_leaving(&task, review).unwrap());
    assert_eq!(also[0].text, "Points 16 et 17, gardés pour ta relecture");
    assert_eq!(also[1].text, "Points 16 and 17, kept for your review");
    assert_eq!(also[0].ids, [16, 17]);
}

#[test]
fn an_undone_promise_gives_back_the_one_each_point_had() {
    let mut task = every_state();
    let ids: Vec<u64> = task.points.iter().take(3).map(|p| p.id).collect();
    task.points[0].point.promised = Some(PointPromise::Review);
    task.points[1].point.promised = None;
    task.points[2].point.promised = Some(PointPromise::Review);
    let done = promised(Some(&task), &ids, PointPromise::NextBatch);
    assert_eq!(
        done.undo.unwrap().call,
        Undoing::Promise(vec![
            (vec![ids[0], ids[2]], Some(PointPromise::Review)),
            (vec![ids[1]], None),
        ])
    );
}

#[test]
fn each_point_that_can_leave_has_its_own_button() {
    let task = task(vec![point(1, "Un"), point(2, "Deux")]);
    let dev = route(When::Now);
    let sends = |task: &BoardTask, route: Option<&PointsRoute>| {
        let sight = Sight {
            route,
            ..Sight::new(task, noon())
        };
        let row = point_row(&sight, &task.points[0]).gestures;
        let send = |all: &[Gesture]| all.iter().find(|g| g.kind == PointGesture::Send).cloned();
        (send(&row.main), send(&row.menu))
    };
    let [fr, en] = both(|| {
        let (main, menu) = sends(&task, Some(&dev));
        let (main, menu) = (main.expect("a button"), menu.expect("an entry"));
        assert!(menu.hint.is_some());
        [main.label, main.hint.expect("a hint"), menu.label]
    });
    assert_eq!(
        fr,
        [
            "Envoyer",
            "Point 1. Dev le reçoit à la fin de son action en cours.",
            "Envoyer à Dev"
        ]
    );
    assert_eq!((&*en[0], &*en[2]), ("Send", "Send to Dev"));
    // Nobody works: the same button starts somebody.
    let mut idle = task.clone();
    idle.status = None;
    let [launch, _] = both(|| sends(&idle, None));
    assert!(launch.0.is_some());
    assert_eq!(launch.1.unwrap().label, "Lancer avec 1 point");
    // Promised: the row says so, and the menu can still send it now.
    let mut promised = point(1, "Un");
    promised.promised = Some(PointPromise::NextBatch);
    let task = super::sample::task(vec![promised]);
    let (main, menu) = sends(&task, Some(&dev));
    assert!(main.is_none() && menu.is_some());
    // An agent has it.
    let mut task = every_state();
    task.points.drain(..4);
    assert_eq!(task.points[0].state, PointState::Doing);
    assert_eq!(sends(&task, Some(&dev)), (None, None));
}
