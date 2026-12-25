//! The journal of a task gives each point its word, its rounds, its number and its place.

use crate::projection::test_util::envelopes;
use crate::projection::{
    PointState, Projection, TASK_POINTS, TaskPoint, TaskRecord, TaskState, point_state,
};
use crate::{
    Actor, AgentRef, ExecutionId, ItemStatus, PointChange, PointChanged, PointPlace, PointPromise,
    PointsOrdered, PointsPromised, PointsReceived, PointsSending, PointsTo, TaskEvent, TaskFollows,
};

/// The journal: the task is line 1, the points are lines 2, 3, 4…
fn journal(texts: &[&str]) -> Vec<TaskEvent> {
    let mut events = vec![TaskEvent::TaskCreated {
        task: "t".into(),
        title: "Task".into(),
        projects: vec!["api".into()],
        groups: vec![],
        description: String::new(),
        success_criteria: vec![],
        ticket_url: None,
        external_content: false,
    }];
    events.extend(texts.iter().map(|text| added(text)));
    events
}

fn added(text: &str) -> TaskEvent {
    TaskEvent::PointAdded {
        text: text.into(),
        review: false,
        replaces: None,
        place: None,
        came_from: None,
        remark: None,
    }
}

fn read(events: &[TaskEvent]) -> TaskRecord {
    let state = TaskState::replay(&envelopes(events.to_vec()));
    // What is stored gives the same state back.
    let stored = serde_json::to_string(&state).unwrap();
    assert_eq!(serde_json::from_str::<TaskState>(&stored).unwrap(), state);
    state.record.unwrap()
}

/// `run` works, nobody else.
fn word(point: &TaskPoint) -> PointState {
    point_state(point, |run: &ExecutionId| run.as_str() == "run")
}

fn words(events: &[TaskEvent]) -> Vec<(u32, PointState)> {
    let record = read(events);
    record.points.iter().map(|p| (p.number, word(p))).collect()
}

fn change(id: u64, change: PointChange) -> TaskEvent {
    TaskEvent::PointChanged(PointChanged { id, change })
}

fn redo(id: u64, note: &str) -> TaskEvent {
    let note = Some(note.to_owned());
    change(
        id,
        PointChange::Judged {
            good: false,
            note,
            seen: Some("v1".into()),
        },
    )
}

fn good(id: u64) -> TaskEvent {
    change(
        id,
        PointChange::Judged {
            good: true,
            note: None,
            seen: None,
        },
    )
}

/// As the first versions wrote it: no intention before.
fn submitted(ids: &[u64], run: &str) -> TaskEvent {
    TaskEvent::PointsSubmitted {
        ids: ids.to_vec(),
        execution: run.into(),
        sending: None,
        settles: None,
    }
}

/// A message to `dev-1` of `run`.
fn sent(ids: &[u64], key: &str) -> [TaskEvent; 2] {
    let to = PointsTo::Agent {
        execution: "run".into(),
        agent: "dev-1".into(),
        message: format!("message-{key}"),
    };
    let half = |ids: &[u64], sending, settles| TaskEvent::PointsSubmitted {
        ids: ids.to_vec(),
        execution: "run".into(),
        sending,
        settles,
    };
    let intent = PointsSending {
        key: key.into(),
        ids: ids.to_vec(),
        to,
    };
    [
        half(&[], Some(intent), None),
        half(ids, None, Some(key.into())),
    ]
}

fn received(ids: &[u64]) -> TaskEvent {
    TaskEvent::PointsReceived(PointsReceived {
        ids: ids.to_vec(),
        execution: "run".into(),
        agent: "dev-1".into(),
    })
}

fn dev(run: &str) -> Actor {
    Actor::Agent(AgentRef {
        execution: run.into(),
        agent: "dev-1".into(),
    })
}

fn says(id: u64, status: ItemStatus, by: Actor, note: &str) -> TaskEvent {
    TaskEvent::ItemUpdated {
        document: TASK_POINTS.into(),
        item: id.to_string(),
        status,
        by,
        note: Some(note.into()),
        agent: None,
    }
}

#[test]
fn an_old_journal_gives_the_words_of_today() {
    let mut events = journal(&["One", "Two", "Three", "Four", "Five"]);
    events.push(submitted(&[2, 3, 4], "run"));
    events.push(submitted(&[5], "stopped"));
    events.push(says(2, ItemStatus::Done, dev("run"), "Done, see a.png"));
    events.push(says(3, ItemStatus::Done, dev("run"), "Done too"));
    events.push(says(3, ItemStatus::Verified, Actor::Human, "Nice"));
    let word = |events: &[TaskEvent]| words(events).into_iter().map(|w| w.1).collect::<Vec<_>>();
    use PointState as S;
    assert_eq!(
        word(&events),
        [S::ToCheck, S::Good, S::Doing, S::ToResume, S::Available]
    );
    let record = read(&events);
    let round = &record.points[0].rounds[0];
    assert_eq!(round.execution, Some("run".into()));
    assert!(round.received_at.is_some() && round.agent.is_none());
    let opinion = record.points[1].opinion().unwrap();
    assert_eq!(
        (opinion.good, opinion.note.as_deref()),
        (true, Some("Nice"))
    );

    // The human puts an answer back to do: again, with their note.
    events.push(says(2, ItemStatus::Todo, Actor::Human, "Not on a phone"));
    // An agent handles a point nobody sent it.
    events.push(says(6, ItemStatus::Done, dev("run"), "I saw it too"));
    assert_eq!(
        word(&events),
        [S::ToResume, S::Good, S::Doing, S::ToResume, S::ToCheck]
    );
    let point = &read(&events).points[0];
    assert_eq!(
        point.opinion().unwrap().note.as_deref(),
        Some("Not on a phone")
    );
    assert!(point.is_waiting(), "it can leave again");
}

/// Lines as an older version wrote them, letter for letter.
#[test]
fn old_lines_read_and_are_written_back_the_same() {
    for line in [
        r#"{"type":"point_added","text":"Blue","review":false,"replaces":null}"#,
        r#"{"type":"point_removed","id":2}"#,
        r#"{"type":"points_submitted","ids":[2],"execution":"run"}"#,
    ] {
        let event: TaskEvent = serde_json::from_str(line).unwrap();
        assert_eq!(serde_json::to_string(&event).unwrap(), line);
    }
    let event = change(2, PointChange::Dropped { reason: None });
    let line = r#"{"type":"point_changed","id":2,"change":{"kind":"dropped"}}"#;
    assert_eq!(serde_json::to_string(&event).unwrap(), line);
    // A state stored before the numbers and the rounds.
    let mut point = serde_json::to_value(&read(&journal(&["One"])).points[0]).unwrap();
    point.as_object_mut().unwrap().remove("number");
    let point: TaskPoint = serde_json::from_value(point).unwrap();
    assert!(point.rounds.is_empty() && point.place.is_none());
}

#[test]
fn a_point_sent_to_an_agent_is_not_received_until_it_is_read() {
    let mut events = journal(&["One", "Two"]);
    events.extend(sent(&[2], "a"));
    assert_eq!(words(&events)[0].1, PointState::Sent);
    let record = read(&events);
    let run: ExecutionId = "run".into();
    assert_eq!(
        record.points[0].carried_by(),
        Some((&run, "dev-1", "message-a"))
    );
    assert!(record.entrusted_to(&run).is_empty());

    events.push(received(&[2]));
    assert_eq!(words(&events)[0].1, PointState::Doing);
    let record = read(&events);
    assert!(record.points[0].carried_by().is_none());
    let entrusted: Vec<u64> = record.entrusted_to(&run).iter().map(|p| p.id).collect();
    assert_eq!(entrusted, [2]);

    // Read: it can no longer be as if it was never asked.
    events.push(change(2, PointChange::Withdrawn));
    events.push(change(2, PointChange::TakenBack));
    assert_eq!(words(&events)[0].1, PointState::Doing);
}

#[test]
fn a_sending_that_was_cancelled_leaves_no_trace() {
    let mut events = journal(&["One"]);
    let before = read(&events).points;
    events.extend(sent(&[2], "a"));
    events.push(change(2, PointChange::TakenBack));
    assert_eq!(read(&events).points, before);

    // Asked again, sent, taken back: still to be done again.
    events.push(submitted(&[2], "run"));
    events.push(says(2, ItemStatus::Done, dev("run"), "Done"));
    events.push(redo(2, "No"));
    events.extend(sent(&[2], "b"));
    assert_eq!(words(&events)[0].1, PointState::Sent);
    events.push(change(2, PointChange::TakenBack));
    assert_eq!(words(&events)[0].1, PointState::ToResume);
    assert_eq!(read(&events).points[0].rounds.len(), 1);
}

#[test]
fn a_point_asked_again_keeps_the_old_answer_and_its_proof() {
    let mut events = journal(&["One"]);
    events.push(submitted(&[2], "run"));
    events.push(says(2, ItemStatus::Doing, dev("run"), ""));
    let proof = "Loaded later. ![proof](before.png)";
    events.push(says(2, ItemStatus::Done, dev("run"), proof));
    events.push(redo(2, "Still slow. ![slow](slow.png)"));
    let first = read(&events).points[0].rounds.clone();
    assert_eq!(first.len(), 1);
    assert!(first[0].started_at.is_some());
    assert_eq!(words(&events)[0].1, PointState::ToResume);

    events.extend(sent(&[2], "b"));
    events.push(received(&[2]));
    events.push(says(2, ItemStatus::Done, dev("run"), "Cached now."));
    events.push(says(
        2,
        ItemStatus::Verified,
        Actor::Agent(AgentRef {
            execution: "run".into(),
            agent: "review-1".into(),
        }),
        "Seen.",
    ));
    let point = read(&events).points.remove(0);
    assert_eq!(word(&point), PointState::ToCheck);
    assert_eq!(point.rounds.len(), 2);
    assert_eq!(point.rounds[0], first[0], "a round is never written again");
    let answer = point.rounds[0].answer.as_ref().unwrap();
    assert_eq!(answer.text.as_deref(), Some(proof));
    let opinion = point.rounds[0].opinion.as_ref().unwrap();
    assert_eq!(opinion.seen.as_deref(), Some("v1"));
    let answer = point.rounds[1].answer.as_ref().unwrap();
    assert_eq!(answer.text.as_deref(), Some("Cached now."));
    assert_eq!(answer.by, dev("run"));
    assert!(answer.checked_by.is_some());
    assert_eq!(point.rounds[1].worker.as_ref().unwrap().agent, "dev-1");
}

#[test]
fn a_judgement_and_a_drop_are_undone() {
    let mut events = journal(&["One"]);
    events.push(submitted(&[2], "run"));
    events.push(says(2, ItemStatus::Done, dev("run"), "Done"));
    let before = read(&events).points.remove(0);
    let restored = |events: &mut Vec<TaskEvent>| {
        events.push(change(2, PointChange::Restored));
        let after = read(events).points.remove(0);
        assert_eq!(after.rounds, before.rounds);
        assert_eq!(after.item.done_by, before.item.done_by);
        assert_eq!(after.submitted, before.submitted);
        assert_eq!(word(&after), PointState::ToCheck);
    };
    events.push(good(2));
    assert_eq!(words(&events)[0].1, PointState::Good);
    restored(&mut events);
    events.push(redo(2, "No"));
    // They changed their mind: still one judgement to undo.
    events.push(good(2));
    restored(&mut events);
    let reason = Some("Too late".to_owned());
    events.push(change(2, PointChange::Dropped { reason }));
    assert_eq!(words(&events)[0].1, PointState::Dropped);
    let log = read(&events).points[0].item.log.clone();
    assert_eq!(log.last().unwrap().text.as_deref(), Some("Too late"));
    restored(&mut events);
    // Nothing left to undo.
    restored(&mut events);

    // Judged then dropped: undone one by one.
    events.push(redo(2, "No"));
    events.push(change(2, PointChange::Dropped { reason: None }));
    events.push(change(2, PointChange::Restored));
    assert_eq!(words(&events)[0].1, PointState::ToResume);
    restored(&mut events);
}

#[test]
fn a_point_an_agent_dropped_comes_back_to_be_done() {
    let mut events = journal(&["One"]);
    events.push(submitted(&[2], "stopped"));
    events.push(says(2, ItemStatus::Dropped, dev("stopped"), "Too big"));
    assert_eq!(words(&events)[0].1, PointState::Dropped);
    events.push(change(2, PointChange::Restored));
    assert_eq!(words(&events)[0].1, PointState::ToResume);
}

#[test]
fn a_number_is_for_life() {
    let mut events = journal(&["One", "Two", "Three"]);
    let numbers = |events: &[TaskEvent]| -> Vec<u32> {
        read(events).points.iter().map(|p| p.number).collect()
    };
    events.push(TaskEvent::PointsOrdered(PointsOrdered { ids: vec![4, 2] }));
    assert_eq!(numbers(&events), [3, 1, 2]);
    // Only one is named: the others keep their order.
    events.push(TaskEvent::PointsOrdered(PointsOrdered { ids: vec![3] }));
    assert_eq!(numbers(&events), [2, 3, 1]);

    events.push(change(4, PointChange::Withdrawn));
    assert_eq!(numbers(&events), [2, 1]);
    events.push(added("Four"));
    assert_eq!(
        numbers(&events),
        [2, 1, 4],
        "its number is never given again"
    );
    events.push(change(4, PointChange::Restored));
    assert_eq!(numbers(&events), [2, 3, 1, 4], "it comes back where it was");
    assert!(read(&events).withdrawn.is_empty());
    // An edit changes nothing to it.
    events.push(TaskEvent::PointAdded {
        text: "Three, clearer".into(),
        review: false,
        replaces: Some(4),
        place: None,
        came_from: None,
        remark: None,
    });
    assert_eq!(numbers(&events), [2, 3, 1, 4]);
}

#[test]
fn a_withdrawn_point_leaves_the_planned_launch_and_its_unread_message() {
    let mut events = journal(&["One", "Two"]);
    events.push(TaskEvent::LaunchScheduled {
        at: "2030-01-01T08:00:00Z".parse().unwrap(),
        orchestration: "default".into(),
        mode: crate::WorkMode::Worktree,
        repos: None,
        end: None,
        points: vec![2, 3],
        agent_review: false,
        code: vec![],
    });
    events.push(change(2, PointChange::Withdrawn));
    let state = TaskState::replay(&envelopes(events.clone()));
    assert_eq!(state.scheduled.unwrap().points, [3]);

    events.extend(sent(&[3], "a"));
    events.push(change(3, PointChange::Withdrawn));
    events.push(change(3, PointChange::Restored));
    let point = read(&events).points.remove(0);
    assert_eq!(
        (word(&point), point.rounds.len()),
        (PointState::Available, 0)
    );
}

#[test]
fn a_promise_is_kept_until_the_point_leaves() {
    let mut events = journal(&["One", "Two"]);
    let promise = |ids: &[u64], to| {
        let ids = ids.to_vec();
        TaskEvent::PointsPromised(PointsPromised { ids, to })
    };
    let promised = |events: &[TaskEvent]| -> Vec<Option<PointPromise>> {
        read(events).points.iter().map(|p| p.promised).collect()
    };
    events.push(promise(&[2, 3], Some(PointPromise::NextBatch)));
    assert_eq!(words(&events)[0].1, PointState::Available, "still to do");
    events.push(promise(&[3], Some(PointPromise::Review)));
    let both = [Some(PointPromise::NextBatch), Some(PointPromise::Review)];
    assert_eq!(promised(&events), both);
    events.push(promise(&[3], None));
    assert_eq!(promised(&events), [Some(PointPromise::NextBatch), None]);
    events.extend(sent(&[2], "a"));
    assert_eq!(promised(&events), [None, None]);
}

#[test]
fn a_point_moved_to_a_task_is_linked_both_ways() {
    let mut events = journal(&["One"]);
    events.push(change(
        2,
        PointChange::MovedTo {
            task: "next".into(),
        },
    ));
    events.push(change(2, PointChange::Restored));
    let point = read(&events).points.remove(0);
    assert_eq!(word(&point), PointState::Dropped, "the other task has it");
    assert_eq!(point.moved_to, Some("next".into()));

    let mut events = journal(&[]);
    let follows = TaskFollows {
        task: "t".into(),
        points: vec![2],
    };
    events.push(TaskEvent::TaskFollows(follows.clone()));
    assert_eq!(read(&events).follows, Some(follows));
}

#[test]
fn a_point_keeps_the_place_it_was_written_at() {
    let place = |excerpt: &str| PointPlace::Terminal {
        excerpt: excerpt.into(),
    };
    let write = |replaces, at: Option<PointPlace>| TaskEvent::PointAdded {
        text: "Text".into(),
        review: false,
        replaces,
        place: at.map(Box::new),
        came_from: None,
        remark: None,
    };
    let mut events = journal(&[]);
    events.push(write(None, Some(place("error"))));
    events.push(write(Some(2), None));
    assert_eq!(read(&events).points[0].place, Some(place("error")));
    events.push(write(Some(2), Some(place("other"))));
    assert_eq!(read(&events).points[0].place, Some(place("other")));
}

fn entrusted(events: &[TaskEvent], run: &str) -> Vec<u64> {
    let record = read(events);
    let points = record.entrusted_to(&run.into());
    points.iter().map(|p| p.id).collect()
}

/// `a` answered, the human wants it again and sends it to `dev-1` of `run`.
fn handed_over() -> Vec<TaskEvent> {
    let mut events = journal(&["One"]);
    events.push(submitted(&[2], "a"));
    events.push(TaskEvent::ItemUpdated {
        document: TASK_POINTS.into(),
        item: "2".into(),
        status: ItemStatus::Done,
        by: dev("a"),
        note: Some("Done".into()),
        agent: dev("a").agent().cloned(),
    });
    events.push(redo(2, "No"));
    events.extend(sent(&[2], "b"));
    events
}

#[test]
fn the_agent_that_had_a_point_does_not_answer_for_the_one_that_has_it_now() {
    let mut events = handed_over();
    assert!(entrusted(&events, "a").is_empty());
    let late = || says(2, ItemStatus::Done, dev("a"), "Done, I said");
    let before = read(&events).points;
    events.push(late());
    assert_eq!(read(&events).points, before, "nobody read the message yet");

    events.push(received(&[2]));
    assert!(entrusted(&events, "a").is_empty());
    assert_eq!(entrusted(&events, "run"), [2]);
    let before = read(&events).points;
    events.push(late());
    assert_eq!(read(&events).points, before);
    events.push(says(2, ItemStatus::Done, dev("run"), "Cached now."));
    let point = read(&events).points.remove(0);
    assert_eq!(word(&point), PointState::ToCheck);
    assert_eq!(point.rounds[1].answer.as_ref().unwrap().by, dev("run"));
}

#[test]
fn a_point_the_human_wants_again_is_theirs_until_they_send_it() {
    let mut events = journal(&["One"]);
    events.push(submitted(&[2], "run"));
    events.push(says(2, ItemStatus::Done, dev("run"), "Done"));
    assert_eq!(entrusted(&events, "run"), [2]);
    events.push(redo(2, "No"));
    assert!(entrusted(&events, "run").is_empty(), "the note is not sent");
    let before = read(&events).points;
    events.push(says(2, ItemStatus::Done, dev("run"), "Done again"));
    assert_eq!(read(&events).points, before);

    events.extend(sent(&[2], "a"));
    events.push(received(&[2]));
    assert_eq!(entrusted(&events, "run"), [2]);
    events.push(says(2, ItemStatus::Done, dev("run"), "Done again"));
    let point = read(&events).points.remove(0);
    assert_eq!((word(&point), point.rounds.len()), (PointState::ToCheck, 2));
}

#[test]
fn an_agent_may_answer_before_the_journal_says_it_read_the_message() {
    let mut events = handed_over();
    events.push(says(2, ItemStatus::Doing, dev("run"), ""));
    assert_eq!(words(&events)[0].1, PointState::Doing);
}

#[test]
fn a_late_agent_changes_nothing_to_what_the_human_closed() {
    let moved = || PointChange::MovedTo {
        task: "next".into(),
    };
    let closings = [
        change(2, PointChange::Dropped { reason: None }),
        change(2, moved()),
        good(2),
        // As the older versions wrote it.
        says(2, ItemStatus::Dropped, Actor::Human, "Too late"),
        says(2, ItemStatus::Verified, Actor::Human, "Nice"),
    ];
    for closing in closings {
        let mut events = journal(&["One"]);
        events.push(submitted(&[2], "run"));
        events.push(says(2, ItemStatus::Done, dev("run"), "Done"));
        events.push(closing);
        assert!(entrusted(&events, "run").is_empty());
        let before = read(&events).points;
        for status in [ItemStatus::Doing, ItemStatus::Done, ItemStatus::Verified] {
            events.push(says(2, status, dev("run"), "Done again"));
        }
        assert_eq!(read(&events).points, before);
    }

    // A point an agent dropped is not a decision of the human.
    let mut events = journal(&["One"]);
    events.push(submitted(&[2], "run"));
    events.push(says(2, ItemStatus::Dropped, dev("run"), "Too big"));
    events.push(says(
        2,
        ItemStatus::Done,
        dev("run"),
        "Smaller than I thought",
    ));
    assert_eq!(words(&events)[0].1, PointState::ToCheck);
}

#[test]
fn a_sending_taken_back_gives_back_what_the_human_could_undo() {
    let mut events = handed_over();
    assert!(
        read(&events).points[0].undo.is_empty(),
        "not while it leaves"
    );
    events.push(change(2, PointChange::TakenBack));
    let cancelled = read(&events).points.remove(0);
    events.truncate(events.len() - 3);
    assert_eq!(cancelled, read(&events).points[0], "it leaves no trace");

    events.push(change(2, PointChange::Restored));
    assert_eq!(words(&events)[0].1, PointState::ToCheck);

    // Dropped on its way, then taken back: undone one by one.
    let mut events = handed_over();
    events.push(change(2, PointChange::Dropped { reason: None }));
    events.push(change(2, PointChange::TakenBack));
    events.push(change(2, PointChange::Restored));
    assert_eq!(words(&events)[0].1, PointState::ToResume);
    events.push(change(2, PointChange::Restored));
    assert_eq!(words(&events)[0].1, PointState::ToCheck);

    // Read: what came before is over.
    let mut events = handed_over();
    events.push(received(&[2]));
    events.push(change(2, PointChange::Restored));
    assert_eq!(words(&events)[0].1, PointState::Doing);
}
