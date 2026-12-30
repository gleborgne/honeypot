//! The tasks the human pinned: right after those that wait for them.

use super::*;

fn pin(data: &mut Data, id: &TaskId) {
    let task = data.tasks.iter_mut().find(|t| &t.id == id).unwrap();
    task.pinned_at = Some(Timestamp::now());
}

#[test]
fn a_pinned_task_leaves_its_group_and_keeps_its_state() {
    let mut data = data();
    let before = view(&data, None);
    let groups = [Group::Moving, Group::Later, Group::Finished];
    let pinned = groups.map(|group| before.rows(group)[0].task.id.clone());
    pinned.iter().for_each(|id| pin(&mut data, id));
    let after = view(&data, None);
    assert_eq!(after.pinned.len(), groups.len());
    for (id, group) in pinned.iter().zip(groups) {
        assert_eq!(after.place_of(id), Some(Group::Pinned));
        assert_eq!(after.find(id).unwrap().group, group);
        assert_eq!(after.rows(group).len(), before.rows(group).len() - 1);
    }
    assert_eq!(after.open(), before.open());
    let back = after.without_pins();
    for group in Group::ALL {
        assert_eq!(
            back.rows(group).len(),
            before.rows(group).len(),
            "{group:?}"
        );
    }
}

#[test]
fn what_waits_for_the_human_or_is_put_away_stays_where_it_is() {
    let mut data = data();
    let before = view(&data, None);
    let (waits, over) = (&before.your_turn[0].task.id, &before.finished[0].task.id);
    pin(&mut data, waits);
    pin(&mut data, over);
    let task = data.tasks.iter_mut().find(|t| &t.id == over).unwrap();
    task.closed_at = Some(Timestamp::now());
    let after = view(&data, None);
    assert_eq!(after.place_of(waits), Some(Group::YourTurn));
    assert_eq!(after.place_of(over), Some(Group::Closed));
    assert!(after.pinned.is_empty());
}

#[test]
fn it_comes_right_after_your_turn() {
    let at = |wanted| Group::ALL.iter().position(|group| *group == wanted);
    assert_eq!(at(Group::Pinned), at(Group::YourTurn).map(|n| n + 1));
}
