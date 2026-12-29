use super::*;
use crate::board::tests::sample::{One, noon};
use honeypot_client::board::BoardClient;
use honeypot_client::mock::MockClient;
use honeypot_client::{Links, ServiceClient};

fn request(task: &str, id: &str) -> Item {
    let key = Key::Request {
        run: format!("run-{task}").as_str().into(),
        request: id.into(),
    };
    Item::new(key, task.into())
}

fn recovery(task: &str) -> Item {
    let key = Key::Recovery {
        task: task.into(),
        run: None,
    };
    Item::new(key, task.into())
}

/// Task A asks twice, B stopped, C asks once.
fn items() -> Vec<Item> {
    vec![
        request("a", "a1"),
        request("a", "a2"),
        recovery("b"),
        request("c", "c1"),
    ]
}

fn without(items: &[Item], gone: usize) -> Vec<Item> {
    let mut items = items.to_vec();
    items.remove(gone);
    items
}

fn shown(queue: &Queue) -> Option<Key> {
    queue.current().map(|item| item.key.clone())
}

fn place(queue: &Queue) -> (usize, usize, usize, usize) {
    let p = queue.position().unwrap();
    (p.task, p.tasks, p.request, p.requests)
}

/// Sends an answer to the item on screen, and the service takes it.
fn answer(queue: &mut Queue) {
    let key = shown(queue).unwrap();
    assert!(queue.send(&key));
    assert!(queue.confirmed(&key));
}

#[test]
fn a_task_counts_once_and_each_request_has_its_place() {
    let mut queue = Queue::new(items());
    assert_eq!(place(&queue), (1, 3, 1, 2));
    answer(&mut queue);
    assert_eq!(place(&queue), (1, 3, 2, 2));
    answer(&mut queue);
    assert_eq!(shown(&queue), Some(recovery("b").key));
    assert_eq!(place(&queue), (2, 3, 1, 1));
}

#[test]
fn it_moves_on_only_when_the_service_confirms() {
    let mut queue = Queue::new(items());
    let key = items()[0].key.clone();
    assert!(queue.send(&key));
    assert_eq!(queue.current().unwrap().state, State::Sending);
    assert!(!queue.send(&key), "a second click sends nothing");
    assert!(!queue.pass(), "an answer on its way cannot be passed");
    queue.failed(&key);
    assert_eq!(shown(&queue), Some(key.clone()));
    assert_eq!(queue.current().unwrap().state, State::Waiting);
    assert_eq!(queue.counts().handled, 0);
    answer(&mut queue);
    assert_eq!(shown(&queue), Some(items()[1].key.clone()));
    assert!(!queue.send(&key), "it is answered");
}

#[test]
fn a_request_answered_elsewhere_is_skipped() {
    let mut queue = Queue::new(items());
    queue.sync(without(&items(), 1), &without(&items(), 1));
    assert_eq!(shown(&queue), Some(items()[0].key.clone()));
    answer(&mut queue);
    assert_eq!(shown(&queue), Some(recovery("b").key));
    let counts = queue.counts();
    assert_eq!((counts.handled, counts.elsewhere, counts.left), (1, 1, 2));
}

#[test]
fn the_one_on_screen_stays_when_it_is_answered_elsewhere() {
    let mut queue = Queue::new(items());
    queue.sync(without(&items(), 0), &without(&items(), 0));
    assert_eq!(queue.current().unwrap().state, State::Elsewhere);
    assert!(!queue.send(&items()[0].key));
    assert!(queue.pass());
    assert_eq!(shown(&queue), Some(items()[1].key.clone()));
    assert_eq!(queue.counts().deferred, 0);
}

#[test]
fn an_answer_that_nobody_waits_for_is_not_counted_as_handled() {
    let mut queue = Queue::new(items());
    let key = items()[0].key.clone();
    queue.send(&key);
    queue.answered_elsewhere(&key);
    assert_eq!(queue.current().unwrap().state, State::Elsewhere);
    assert_eq!(queue.counts().handled, 0);
}

#[test]
fn an_answer_on_its_way_is_not_taken_for_one_given_elsewhere() {
    let mut queue = Queue::new(items());
    let key = items()[0].key.clone();
    queue.send(&key);
    queue.sync(without(&items(), 0), &without(&items(), 0));
    assert_eq!(queue.current().unwrap().state, State::Sending);
    assert!(queue.confirmed(&key));
    assert_eq!(queue.counts().handled, 1);
}

#[test]
fn an_answered_request_still_listed_for_a_moment_does_not_come_back() {
    let mut queue = Queue::new(items());
    answer(&mut queue);
    queue.sync(items(), &items());
    assert_eq!(shown(&queue), Some(items()[1].key.clone()));
    assert_eq!(queue.counts().new, 0);
}

#[test]
fn passing_ends_after_one_round_and_the_passed_ones_come_back_on_demand() {
    let mut queue = Queue::new(items());
    for _ in 0..4 {
        assert!(queue.pass());
    }
    assert_eq!(queue.current(), None);
    assert!(!queue.pass());
    assert_eq!((queue.counts().deferred, queue.counts().left), (4, 0));
    queue.revisit();
    assert_eq!(place(&queue), (1, 3, 1, 2));
    assert_eq!(queue.counts().deferred, 0);
}

#[test]
fn a_passed_request_comes_after_all_the_others() {
    let mut queue = Queue::new(items());
    queue.pass();
    for _ in 0..3 {
        answer(&mut queue);
    }
    assert_eq!(queue.current(), None);
    queue.revisit();
    assert_eq!(shown(&queue), Some(items()[0].key.clone()));
}

#[test]
fn a_passed_request_answered_elsewhere_is_no_longer_passed() {
    let mut queue = Queue::new(items());
    queue.pass();
    queue.sync(without(&items(), 0), &without(&items(), 0));
    assert_eq!((queue.counts().deferred, queue.counts().elsewhere), (0, 1));
}

#[test]
fn new_requests_wait_until_the_human_takes_them() {
    let mut queue = Queue::new(items());
    let mut seen = vec![request("d", "d1")];
    seen.extend(items());
    queue.sync(seen.clone(), &seen);
    queue.sync(seen.clone(), &seen);
    assert_eq!(queue.counts().new, 1);
    assert_eq!(place(&queue), (1, 3, 1, 2));
    queue.take_arrivals();
    assert_eq!(shown(&queue), Some(items()[0].key.clone()));
    assert_eq!(place(&queue), (1, 4, 1, 2));
    for _ in 0..4 {
        queue.pass();
    }
    assert_eq!(shown(&queue), Some(request("d", "d1").key));
}

#[test]
fn a_new_request_answered_elsewhere_leaves_the_new_ones() {
    let mut queue = Queue::new(items());
    let mut seen = items();
    seen.push(request("d", "d1"));
    queue.sync(seen.clone(), &seen);
    queue.sync(items(), &items());
    assert_eq!(queue.counts().new, 0);
}

#[test]
fn new_requests_open_the_queue_again_after_its_end() {
    let mut queue = Queue::new(vec![request("a", "a1")]);
    answer(&mut queue);
    assert_eq!(queue.current(), None);
    let seen = [request("d", "d1")];
    queue.sync(seen.to_vec(), &seen);
    assert_eq!(queue.current(), None, "nothing opens by itself");
    queue.take_arrivals();
    assert_eq!(shown(&queue), Some(request("d", "d1").key));
}

#[test]
fn a_run_that_stops_again_is_a_new_item() {
    let mut queue = Queue::new(vec![recovery("b"), request("c", "c1")]);
    answer(&mut queue);
    let only_c = [request("c", "c1")];
    queue.sync(only_c.to_vec(), &only_c);
    let both = [recovery("b"), request("c", "c1")];
    queue.sync(both.to_vec(), &both);
    assert_eq!(queue.counts().new, 1);
    queue.take_arrivals();
    let key = recovery("b").key;
    assert!(queue.send(&key), "the new one can be answered");
}

#[test]
fn a_filter_changed_meanwhile_closes_nothing() {
    let mut queue = Queue::new(items());
    queue.sync(vec![], &items());
    assert_eq!((queue.counts().left, queue.counts().elsewhere), (4, 0));
}

#[test]
fn leaving_comes_back_to_the_task_or_its_nearest_neighbour() {
    let queue = Queue::new(items());
    let back = |seen: &str, listed: &[&str]| {
        let listed: Vec<TaskId> = listed.iter().map(|id| TaskId::from(*id)).collect();
        queue
            .nearest(&seen.into(), &listed)
            .map(|id| id.to_string())
    };
    assert_eq!(back("b", &["a", "b", "c"]).as_deref(), Some("b"));
    assert_eq!(back("b", &["a", "c"]).as_deref(), Some("c"));
    assert_eq!(back("c", &["a"]).as_deref(), Some("a"));
    assert_eq!(back("c", &[]), None);
}

#[test]
fn an_empty_queue_shows_its_end() {
    let mut queue = Queue::new(vec![]);
    assert_eq!((queue.current(), queue.position()), (None, None));
    assert!(!queue.pass());
}

#[test]
fn it_follows_the_board_its_filter_and_its_order() {
    let mock = MockClient::new();
    let (tasks, cards) = (mock.board().unwrap(), mock.kanban().unwrap());
    let inbox = mock.inbox().unwrap();
    let time = Timestamp::now();
    let of = |project: Option<&str>| {
        let only = project.map(|id| Links::from(vec![id.into()]));
        let board = crate::board::board(&tasks, &cards, &inbox, only.as_ref(), time);
        let items = pending(&board, &inbox, time);
        let mut shown: Vec<TaskId> = items.iter().map(|i| i.task.clone()).collect();
        shown.dedup();
        let rows: Vec<TaskId> = board.your_turn.iter().map(|r| r.task.id.clone()).collect();
        assert_eq!(shown, rows, "every task of the group, once, in its order");
        items
    };
    let all = of(None);
    assert!(all.iter().any(|i| matches!(i.key, Key::Recovery { .. })));
    // No alert, no proposal, nothing the concierge still looks at.
    let requests = all.iter().filter(|i| matches!(i.key, Key::Request { .. }));
    assert_eq!(
        requests.count(),
        inbox.iter().filter(|d| needs_you(d, time)).count()
    );
    assert!(of(Some("inwink-ui")).len() < all.len());
}

#[test]
fn the_words_typed_on_the_board_limit_the_queue() {
    let client = MockClient::new();
    let (tasks, inbox) = (client.board().unwrap(), client.inbox().unwrap());
    let (cards, now) = (client.kanban().unwrap(), Timestamp::now());
    let all = crate::board::board(&tasks, &cards, &inbox, None, now);
    let title = all.your_turn[1].task.title.clone();
    let some = crate::task_filter::narrow(all.clone(), &title);
    let mut queue = Queue::new(pending(&some, &inbox, now));
    assert_eq!(place(&queue).1, some.your_turn.len());
    assert!(some.your_turn.len() < all.your_turn.len());
    // What the words hide is still open: it is neither settled elsewhere nor new.
    queue.sync(pending(&some, &inbox, now), &pending(&all, &inbox, now));
    let counts = queue.counts();
    assert_eq!((counts.elsewhere, counts.new), (0, 0));
    let none = crate::task_filter::narrow(all, "no such task");
    assert!(pending(&none, &inbox, now).is_empty());
}

/// Two agents of one task wait for the same thing: the human closes the task once.
#[test]
fn the_last_reviews_of_a_task_are_one_request() {
    let review = |last_step, verdict| DecisionBody::DiffReview {
        summary: String::new(),
        files: 1,
        last_step,
        unchanged: false,
        verdict,
    };
    let blocked = honeypot_client::VerdictView {
        kind: honeypot_client::VerdictKind::ChangesRequested,
        agent: "Reviewer".into(),
        points: vec!["The menu".into()],
        criteria: Vec::new(),
    };
    let mut one = One::running()
        .asks(review(true, None))
        .asks(review(true, None))
        .asks(review(false, None))
        .asks(review(true, Some(blocked)));
    for (ix, asked) in one.inbox.iter_mut().enumerate() {
        asked.id = format!("r{ix}").into();
        asked.minutes_ago = 40 - 10 * u32::try_from(ix).unwrap();
    }
    let ids = |one: &One| -> Vec<String> {
        let asked = requests_of(&one.task.id, &one.inbox, noon());
        asked.iter().map(|d| d.id.to_string()).collect()
    };
    // The latest of the two; the one with steps left and the blocked one stay apart.
    assert_eq!(ids(&one), ["r1", "r2", "r3"]);
    // The review of another task is not the same work.
    one.inbox[0].task = "another".into();
    assert_eq!(ids(&one), ["r1", "r2", "r3"]);
    assert!(told_elsewhere(one.inbox.iter()).is_empty());
}
