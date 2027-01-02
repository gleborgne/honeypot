use super::*;
use crate::AgentRole;
use crate::event::TaskUpdate;
use crate::projection::test_util::envelopes;

fn registered(agent: &str, parent: Option<&str>) -> ExecutionEvent {
    ExecutionEvent::AgentRegistered {
        step: "build".into(),
        agent: agent.to_owned(),
        name: agent.to_owned(),
        role: AgentRole::Supervisor,
        repo: None,
        parent: parent.map(str::to_owned),
        label: None,
        worktree: None,
        key: None,
        prompt: None,
        optional: false,
        early_result: false,
        worker: false,
        runs_on: Default::default(),
    }
}

fn says(agent: &str, text: &str) -> ExecutionEvent {
    ExecutionEvent::AgentMessage {
        step: "build".into(),
        agent: agent.to_owned(),
        text: text.to_owned(),
    }
}

fn turn_ends(agent: &str) -> ExecutionEvent {
    ExecutionEvent::AgentTurnCompleted {
        step: "build".into(),
        agent: agent.to_owned(),
        usage: None,
    }
}

fn succeeds(agent: &str) -> ExecutionEvent {
    ExecutionEvent::AgentStatusChanged {
        step: "build".into(),
        agent: agent.to_owned(),
        status: AgentRunStatus::Succeeded,
    }
}

fn human(agent: &str, id: &str, delivery: MessageDelivery) -> ExecutionEvent {
    ExecutionEvent::HumanMessage {
        step: "build".into(),
        agent: agent.to_owned(),
        id: id.to_owned(),
        text: "How far are you?".to_owned(),
        attachments: Vec::new(),
        delivery,
        by: Actor::Human,
    }
}

fn asks(request: &str) -> ExecutionEvent {
    ExecutionEvent::HumanRequested {
        request: request.into(),
        step: "build".into(),
        kind: HumanRequestKind::AskHuman,
        prompt: "Which one?".into(),
        agent: Some("dev-2".into()),
        options: vec!["A".into(), "B".into()],
        missing: Vec::new(),
    }
}

fn permission(request: &str) -> ExecutionEvent {
    ExecutionEvent::PermissionRequested {
        request: request.into(),
        step: "build".into(),
        agent: "dev-2".into(),
        tool: "Bash".into(),
        input: serde_json::Value::Null,
    }
}

fn run(events: Vec<ExecutionEvent>) -> Vec<ThreadItem> {
    run_thread(&"e1".into(), &envelopes(events))
        .into_iter()
        .map(|e| e.item)
        .collect()
}

fn texts(items: &[ThreadItem]) -> Vec<&str> {
    items
        .iter()
        .filter_map(|i| match i {
            ThreadItem::AgentMessage { text, .. } | ThreadItem::Message { text, .. } => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn only_the_last_word_of_the_agents_in_charge_is_kept() {
    let items = run(vec![
        registered("lead-1", None),
        says("lead-1", "I start."),
        registered("dev-2", Some("lead-1")),
        says("dev-2", "Done, child."),
        turn_ends("dev-2"),
        succeeds("dev-2"),
        says("lead-1", "All done."),
        turn_ends("lead-1"),
        succeeds("lead-1"),
    ]);
    assert_eq!(texts(&items), ["All done."]);
}

#[test]
fn a_message_gets_the_answer_of_the_turn_that_read_it() {
    let items = run(vec![
        registered("lead-1", None),
        registered("dev-2", Some("lead-1")),
        human("dev-2", "m1", MessageDelivery::NextTurn),
        says("dev-2", "Still on the old work."),
        turn_ends("dev-2"),
        ExecutionEvent::HumanMessageDelivered {
            step: "build".into(),
            agent: "dev-2".into(),
            message: "m1".into(),
        },
        says("dev-2", "Half way."),
        turn_ends("dev-2"),
        says("dev-2", "Not for the user."),
        turn_ends("dev-2"),
    ]);
    assert_eq!(texts(&items), ["How far are you?", "Half way."]);
    assert!(matches!(
        items[0],
        ThreadItem::Message {
            delivered: true,
            ..
        }
    ));
}

#[test]
fn a_message_that_waits_is_named_edited_and_taken_back() {
    let held = |id: &str| human("dev-1", id, MessageDelivery::NextTurn);
    let items = run(vec![
        held("m1"),
        held("m2"),
        ExecutionEvent::HumanMessageEdited {
            step: "s".into(),
            agent: "dev-1".into(),
            message: "m1".into(),
            text: "Better".into(),
        },
        ExecutionEvent::HumanMessageRemoved {
            step: "s".into(),
            agent: "dev-1".into(),
            message: "m2".into(),
        },
    ]);
    let [
        ThreadItem::Message {
            message,
            text,
            delivered,
            ..
        },
    ] = items.as_slice()
    else {
        panic!("{items:?}");
    };
    assert_eq!(
        (message.as_deref(), text.as_str(), *delivered),
        (Some("m1"), "Better", false)
    );
}

#[test]
fn questions_stay_with_their_answer_and_permissions_leave() {
    let items = run(vec![
        asks("q1"),
        permission("p1"),
        asks("q2"),
        permission("p2"),
        ExecutionEvent::HumanAnswered {
            request: "q1".into(),
            answer: HumanAnswer::Reply { text: "B".into() },
            by: Actor::Human,
            source: None,
            device: None,
            message: Some("m-answer".into()),
        },
        ExecutionEvent::PermissionAnswered {
            request: "p1".into(),
            decision: crate::PermissionDecision::AllowOnce,
            device: None,
        },
    ]);
    assert_eq!(items.len(), 3, "{items:?}");
    let ThreadItem::Question {
        agent,
        options,
        answer: Some(answer),
        ..
    } = &items[0]
    else {
        panic!("{items:?}");
    };
    assert_eq!(answer.message.as_deref(), Some("m-answer"));
    assert_eq!(agent.as_deref(), Some("dev-2"));
    assert_eq!(options.len(), 2);
    assert_eq!(answer.by, Actor::Human);
    assert!(matches!(
        &items[1],
        ThreadItem::Question {
            answer: None,
            withdrawn: false,
            ..
        }
    ));
    assert!(matches!(&items[2], ThreadItem::Permission { request, .. } if *request == "p2".into()));
}

#[test]
fn the_end_of_a_run_closes_its_requests() {
    let items = run(vec![
        asks("q1"),
        permission("p1"),
        ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Cancelled,
            reason: None,
        },
    ]);
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(matches!(
        items[0],
        ThreadItem::Question {
            withdrawn: true,
            ..
        }
    ));
    assert!(matches!(items[1], ThreadItem::RunEnded { .. }));
}

#[test]
fn a_document_shows_once_and_a_proposal_with_its_outcome() {
    let published = |version| TaskEvent::DocumentPublished {
        document: "audit".into(),
        kind: DocumentKind::Audit,
        title: "Audit".into(),
        summary: "Slow queries".into(),
        version,
        by: Actor::Human,
        items: Vec::new(),
        execution: None,
        step: None,
        code: None,
        questions: Vec::new(),
        tries: Vec::new(),
    };
    let thread = task_thread(&envelopes(vec![
        published(1),
        TaskEvent::TaskProposed {
            proposal: "p".into(),
            execution: "e1".into(),
            title: "Add an index".into(),
            description: String::new(),
            success_criteria: Vec::new(),
            proposed_by: "dev-2".into(),
            step: "build".into(),
        },
        published(2),
        TaskEvent::TaskProposalResolved {
            proposal: "p".into(),
            accepted_as: Some("t2".into()),
        },
    ]));
    assert_eq!(thread.len(), 2, "{thread:?}");
    assert!(matches!(
        &thread[0].item,
        ThreadItem::Proposal {
            resolution: ProposalResolution::Accepted,
            ..
        }
    ));
    assert!(matches!(
        &thread[1].item,
        ThreadItem::Document { version: 2, .. }
    ));
}

fn update(kind: TaskUpdateKind, agent: &str, text: &str) -> ExecutionEvent {
    ExecutionEvent::TaskUpdate(TaskUpdate {
        step: "build".into(),
        agent: agent.to_owned(),
        kind,
        topic: "t".into(),
        text: text.to_owned(),
    })
}

/// The updates the human reads: author, text, how many they stand for besides.
fn updates(events: &[(i64, ExecutionEvent)]) -> Vec<(String, String, u32)> {
    let mut journal = envelopes(events.iter().map(|(_, e)| e.clone()).collect());
    for (env, (seconds, _)) in journal.iter_mut().zip(events) {
        env.ts = Timestamp::from_second(*seconds).unwrap();
    }
    run_thread(&"r1".into(), &journal)
        .into_iter()
        .filter_map(|e| match e.item {
            ThreadItem::Update {
                from,
                text,
                earlier,
                ..
            } => Some((from.agent, text, earlier)),
            _ => None,
        })
        .collect()
}

#[test]
fn updates_that_come_in_a_burst_take_one_place() {
    use TaskUpdateKind::{Finding, Milestone};
    let shown = updates(&[
        (0, update(Milestone, "dev-1", "Lot 1 done")),
        (10, update(Milestone, "dev-2", "Lot 9 done")),
        (30, update(Finding, "dev-1", "The cache ignores the locale")),
        (60, update(Milestone, "dev-1", "Lot 2 done")),
        (600, update(Milestone, "dev-1", "Lot 3 done")),
    ]);
    let line = |agent: &str, text: &str, earlier| (agent.to_owned(), text.to_owned(), earlier);
    assert_eq!(
        shown,
        [
            line("dev-2", "Lot 9 done", 0),
            line("dev-1", "The cache ignores the locale", 0),
            line("dev-1", "Lot 2 done", 1),
            line("dev-1", "Lot 3 done", 0),
        ]
    );
}

#[test]
fn a_repeated_update_shows_once_and_no_warning_hides_another() {
    use TaskUpdateKind::Warning;
    let shown = updates(&[
        (0, update(Warning, "dev-1", "The tests need Docker")),
        (5, update(Warning, "dev-1", "The licence of x changed")),
        (4000, update(Warning, "dev-1", " The tests need Docker")),
    ]);
    let texts: Vec<_> = shown.iter().map(|(_, t, n)| (t.as_str(), *n)).collect();
    assert_eq!(
        texts,
        [
            ("The tests need Docker", 1),
            ("The licence of x changed", 0)
        ]
    );
}

#[test]
fn a_message_to_the_task_is_delivered_once_it_is_settled() {
    let written = |to_sort| TaskEvent::MessagePosted {
        id: "m1".into(),
        by: Actor::Human,
        text: "Mobile first.".into(),
        to_sort,
    };
    let delivered = |events: Vec<TaskEvent>| match &task_thread(&envelopes(events))[0].item {
        ThreadItem::Message { delivered, .. } => *delivered,
        other => panic!("{other:?}"),
    };
    // Written before a message could wait.
    assert!(delivered(vec![written(false)]));
    assert!(!delivered(vec![written(true)]));
    let settled = TaskEvent::MessageSettled { id: "m1".into() };
    assert!(delivered(vec![written(true), settled]));
}
