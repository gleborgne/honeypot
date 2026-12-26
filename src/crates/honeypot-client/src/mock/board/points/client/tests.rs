use honeypot_core::projection::PointState as S;

use super::*;

const MAILS: &str = "t-mails";

fn point(client: &MockClient, task: &str, number: u32) -> PointView {
    let points = client.board_task(&task.into()).unwrap().points;
    let found = points.into_iter().find(|p| p.number == number);
    found.expect("a point with this number")
}

fn code<T: std::fmt::Debug>(answer: ClientResult<T>) -> String {
    match answer {
        Err(ClientError::Api { code, .. }) => code,
        other => panic!("not a refusal: {other:?}"),
    }
}

/// Every situation the screens tell apart is in the demo.
#[test]
fn one_task_of_the_demo_has_a_point_in_each_state() {
    let client = MockClient::new();
    let task = client.board_task(&MAILS.into()).unwrap();
    let states: Vec<S> = task.points.iter().map(|p| p.state).collect();
    let expected = [
        S::Good,
        S::Available,
        S::Available,
        S::ToResume,
        S::Sent,
        S::Doing,
        S::Dropped,
        S::Available,
        S::ToCheck,
    ];
    assert_eq!(states, expected);
    let count = &task.glance.points;
    assert_eq!(
        (count.todo, count.doing, count.to_check, count.closed),
        (5, 1, 1, 2)
    );
    let redo = &task.points[3];
    assert_eq!(redo.promised, Some(PointPromise::NextBatch));
    assert!(redo.rounds[0].answer.is_some(), "the old answer stays");
    assert_eq!(client.private_points(&BIG_TASK.into()).unwrap().len(), 2);
    let draft = client.review_draft(&"t-theme".into()).unwrap();
    assert_eq!((draft.revision, draft.comments.len()), (3, 1));
}

#[test]
fn a_point_goes_to_the_agent_then_back_to_the_human() {
    let client = MockClient::new();
    let task = TaskId::from(MAILS);
    let id = point(&client, MAILS, 2).id;
    let route = client.send_points(&task, &[id], None).unwrap();
    assert_eq!(Some(&route), client.points_route(&task).unwrap().as_ref());
    assert_eq!(route.when, When::EndOfTurn);
    assert_eq!(point(&client, MAILS, 2).state, S::Sent);
    assert_eq!(code(client.send_points(&task, &[id], None)), "stale_points");

    client.take_back_point(&task, id).unwrap();
    assert_eq!(point(&client, MAILS, 2).state, S::Available);
    client.delete_point(&task, id).unwrap();
    assert_eq!(client.restore_point(&task, id).unwrap().number, 2);
    // Read by the agent: it can only be dropped.
    let read = point(&client, MAILS, 6).id;
    assert_eq!(code(client.delete_point(&task, read)), "point_received");
    client.drop_point(&task, read, Some("Plus utile")).unwrap();
    assert_eq!(point(&client, MAILS, 6).state, S::Dropped);
    assert_eq!(client.restore_point(&task, read).unwrap().state, S::Doing);
}

#[test]
fn a_judgement_starts_nothing_and_can_be_undone() {
    let client = MockClient::new();
    let task = TaskId::from(MAILS);
    let id = point(&client, MAILS, 9).id;
    let redo = Judgement {
        note: Some("Encore en français.".into()),
        ..Judgement::default()
    };
    let judged = client.judge_point(&task, id, &redo).unwrap();
    assert_eq!(judged.state, S::ToResume);
    assert_eq!(client.restore_point(&task, id).unwrap().state, S::ToCheck);
    let good = Judgement {
        good: true,
        ..Judgement::default()
    };
    let judged = client.judge_point(&task, id, &good).unwrap();
    assert_eq!(judged.state, S::Good);
    let waiting = point(&client, MAILS, 2).id;
    let refusal = client.judge_point(&task, waiting, &good);
    assert_eq!(code(refusal), "nothing_to_judge");
}

#[test]
fn points_move_to_a_task_of_their_own_and_leave_with_its_launch() {
    let client = MockClient::new();
    let task = TaskId::from(MAILS);
    let ids = [2, 6].map(|n| point(&client, MAILS, n).id);
    let new = client.points_to_task(&task, &ids, None).unwrap();
    let made = client.board_task(&new).unwrap();
    assert_eq!(made.title, point(&client, MAILS, 2).item.title);
    assert_eq!(made.points.len(), 2);
    assert!(made.points[1].place.is_some());
    let next = Some(PointPromise::NextBatch);
    assert!(made.points.iter().all(|p| p.promised == next));
    let left = point(&client, MAILS, 6);
    assert_eq!((left.state, left.moved_to.clone()), (S::Dropped, Some(new)));
}

#[test]
fn a_private_point_gets_its_number_when_it_is_shared() {
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let points = client.board_task(&task).unwrap().points.len();
    let mine = client.private_points(&task).unwrap();
    let shared = client
        .share_private_point(&task, &mine[0].id, false)
        .unwrap();
    assert_eq!(shared.number as usize, points + 1);
    assert_eq!(shared.state, S::Available);
    assert!(shared.place.is_some());
    assert_eq!(client.private_points(&task).unwrap(), mine[1..]);
}

#[test]
fn a_draft_read_before_another_write_is_refused() {
    let client = MockClient::new();
    let task = TaskId::from("t-theme");
    let read = client.review_draft(&task).unwrap();
    let mine = ReviewDraft {
        message: "Autre texte".into(),
        ..read.clone()
    };
    let saved = client.save_review_draft(&task, &mine).unwrap();
    assert!(matches!(saved, DraftSaved::Saved(d) if d.revision == read.revision + 1));
    let late = client.save_review_draft(&task, &read).unwrap();
    assert!(matches!(late, DraftSaved::Changed(d) if d.message == "Autre texte"));
    let emptied = client.empty_review_draft(&task, read.revision + 1).unwrap();
    assert!(matches!(emptied, DraftSaved::Saved(d) if d.is_empty()));
}

#[test]
fn the_order_and_the_promises_follow_the_human() {
    let client = MockClient::new();
    let task = TaskId::from("t-sync");
    let ids: Vec<u64> = (client.board_task(&task).unwrap().points.iter())
        .map(|p| p.id)
        .collect();
    client.order_points(&task, &[ids[1]]).unwrap();
    let points = client.board_task(&task).unwrap().points;
    let numbers: Vec<u32> = points.iter().map(|p| p.number).collect();
    assert_eq!(numbers, [2, 1], "a point keeps its number");

    let next = Some(PointPromise::NextBatch);
    client.promise_points(&task, &ids, next).unwrap();
    assert_eq!(client.points_route(&task).unwrap(), None);
    assert_eq!(
        code(client.send_points(&task, &ids, None)),
        "nobody_at_work"
    );
    client.promise_points(&task, &ids, None).unwrap();
    assert_eq!(point(&client, "t-sync", 1).promised, None);
}
