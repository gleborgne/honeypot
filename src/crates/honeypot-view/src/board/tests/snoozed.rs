//! The tasks the human put aside, and when they come back.

use jiff::ToSpan;

use super::*;

fn snooze(data: &mut Data, id: &str, at: Timestamp) {
    let task = data.tasks.iter_mut().find(|t| t.id.as_str() == id).unwrap();
    task.snoozed_at = Some(at);
}

fn first(rows: &[Row]) -> String {
    rows[0].task.id.to_string()
}

#[test]
fn a_task_that_waits_or_is_over_goes_to_its_own_group() {
    let mut data = data();
    let before = view(&data, None);
    let (waits, over) = (first(&before.your_turn), first(&before.finished));
    let now = Timestamp::now();
    snooze(&mut data, &waits, now);
    snooze(&mut data, &over, now);
    let after = view(&data, None);
    let aside = ids(&after.snoozed);
    assert!(aside.contains(&waits.as_str()) && aside.contains(&over.as_str()));
    assert_eq!(after.your_turn.len(), before.your_turn.len() - 1);
    assert_eq!(after.finished.len(), before.finished.len() - 1);
}

#[test]
fn a_task_at_work_is_not_put_aside() {
    let mut data = data();
    let moving = first(&view(&data, None).moving);
    snooze(&mut data, &moving, Timestamp::now());
    let after = view(&data, None);
    assert!(after.snoozed.is_empty() && ids(&after.moving).contains(&moving.as_str()));
}

#[test]
fn what_is_new_brings_it_back() {
    let mut data = data();
    let before = view(&data, None);
    let now = Timestamp::now();
    // Put aside before the run ended: there is something new to read.
    let over = first(&before.finished);
    snooze(&mut data, &over, now - 1.minute());
    let task = data.tasks.iter_mut().find(|t| t.id.as_str() == over);
    task.unwrap().ended_at = Some(now);
    let gate = |d: &Decision| {
        matches!(
            d.body,
            DecisionBody::DiffReview { .. } | DecisionBody::PlanReview { .. }
        )
    };
    let asks = before
        .your_turn
        .iter()
        .find(|r| r.decision.as_ref().is_some_and(|d| !gate(d)));
    let asks = asks.unwrap().task.id.clone();
    snooze(&mut data, asks.as_str(), now - 1.minute());
    for decision in data.inbox.iter_mut().filter(|d| d.task == asks) {
        decision.asked_at = Some(now);
    }
    let after = view(&data, None);
    assert_eq!(ids(&after.snoozed), Vec::<&str>::new());
    assert!(ids(&after.finished).contains(&over.as_str()));
    assert!(ids(&after.your_turn).contains(&asks.as_str()));
}

#[test]
fn a_finished_task_says_its_hour_then_the_day() {
    let mut data = data();
    let over = first(&view(&data, None).finished);
    let now = Timestamp::now();
    let mut when = |ago: jiff::Span| {
        let task = data.tasks.iter_mut().find(|t| t.id.as_str() == over);
        let task = task.unwrap();
        (task.ended_at, task.updated_at) = (Some(now - ago), now - ago);
        let after = view(&data, None);
        let row = after.finished.iter().find(|r| r.task.id.as_str() == over);
        row.unwrap().when.clone()
    };
    let today = trf(
        "ui.board.at",
        &[("time", crate::viewmodel::local_clock(now))],
    );
    assert_eq!(when(0.minutes()), today);
    assert_eq!(when(24.hours()), tr("ui.list.yesterday"));
    assert_eq!(when(72.hours()), crate::viewmodel::format_span(72 * 3600));
}

#[test]
fn it_comes_back_when_its_time_is_over() {
    let mut data = data();
    let over = first(&view(&data, None).finished);
    let now = Timestamp::now();
    snooze(&mut data, &over, now - 1.minute());
    let mut until = |until: Timestamp| {
        let task = data.tasks.iter_mut().find(|t| t.id.as_str() == over);
        task.unwrap().snoozed_until = Some(until);
        let after = view(&data, None);
        let row = after.find(&TaskId::from(over.as_str())).unwrap();
        (row.group, row.when.clone())
    };
    let left = crate::viewmodel::format_span(4 * 3600);
    let words = trf("ui.board.snooze_left", &[("time", left)]);
    assert_eq!(
        until(now + 4.hours() + 30.seconds()),
        (Group::Snoozed, words)
    );
    assert_eq!(until(now - 1.second()).0, Group::Finished);
}
