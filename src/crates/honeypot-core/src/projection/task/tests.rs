use super::*;
use crate::Actor;
use crate::projection::test_util::envelopes;

fn created() -> TaskEvent {
    TaskEvent::TaskCreated {
        task: "t".into(),
        title: "Task".into(),
        projects: vec!["api".into(), "web".into(), "api".into()],
        groups: vec![],
        description: String::new(),
        success_criteria: vec![],
        ticket_url: None,
        external_content: false,
    }
}

fn replay(events: Vec<TaskEvent>) -> TaskState {
    TaskState::replay(&envelopes(events))
}

#[test]
fn projects_are_linked_once_and_in_order() {
    let record = replay(vec![created()]).record.unwrap();
    assert_eq!(record.projects, ["api".into(), "web".into()]);
    assert_eq!(record.main_project(), Some(&"api".into()));
    let record = replay(vec![
        created(),
        TaskEvent::ProjectsLinked {
            projects: vec!["web".into()],
            groups: vec![],
        },
    ])
    .record
    .unwrap();
    assert_eq!(record.main_project(), Some(&"web".into()));
    let record = replay(vec![
        created(),
        TaskEvent::ProjectsLinked {
            projects: vec![],
            groups: vec![],
        },
    ])
    .record
    .unwrap();
    assert_eq!(record.main_project(), None);
}

#[test]
fn a_message_waits_until_it_is_settled() {
    let written = |id: &str, to_sort| TaskEvent::MessagePosted {
        id: id.into(),
        by: Actor::Human,
        text: format!("text of {id}"),
        to_sort,
    };
    let mut events = vec![
        created(),
        written("m1", true),
        written("old", false),
        written("m2", true),
    ];
    let waiting = |events: &[TaskEvent]| -> Vec<String> {
        let state = replay(events.to_vec());
        state.to_sort.into_iter().map(|m| m.id).collect()
    };
    assert_eq!(waiting(&events), ["m1", "m2"]);
    events.push(TaskEvent::MessageSettled { id: "m1".into() });
    assert_eq!(waiting(&events), ["m2"]);
}

#[test]
fn events_before_the_creation_are_ignored() {
    let state = replay(vec![TaskEvent::TaskClosed]);
    assert!(state.task.is_none() && state.record.is_none());
}

#[test]
fn runs_started_by_agents_hang_below_the_run_of_the_human() {
    let run = |id: &str, parent: Option<&str>| TaskEvent::ExecutionCreated {
        chat: None,
        execution: id.into(),
        project: "api".into(),
        orchestration: "dev".into(),
        origin: parent.map(|p| RunOrigin {
            execution: p.into(),
            agent: "lead-1".into(),
            key: id.into(),
            title: id.into(),
            prompt: "Do it.".into(),
        }),
    };
    let record = replay(vec![
        created(),
        run("old", None),
        run("old-child", Some("old")),
        run("root", None),
        run("child", Some("root")),
        run("grandchild", Some("child")),
    ])
    .record
    .unwrap();
    let humans: Vec<_> = record.human_executions().map(|e| e.as_str()).collect();
    assert_eq!(humans, ["old", "root"]);
    let below = |id: &str| -> Vec<String> {
        record
            .runs_below(&id.into())
            .iter()
            .map(|e| e.execution.to_string())
            .collect()
    };
    assert_eq!(below("root"), ["child", "grandchild"]);
    assert_eq!(below("old"), ["old-child"]);

    use ExecutionStatus as S;
    let status = |root: S| {
        record.current_status(move |e| {
            Some(match e.as_str() {
                "root" => root,
                "old" => S::Succeeded,
                "grandchild" => S::WaitingAnswer,
                _ => S::Running,
            })
        })
    };
    assert_eq!(status(S::Running), Some(S::WaitingAnswer));
    // A run that is over says so, whatever its children left behind.
    assert_eq!(status(S::Failed), Some(S::Failed));
}

#[test]
fn among_runs_side_by_side_the_one_that_needs_the_human_most_leads() {
    use ExecutionStatus as S;
    let run = |id: &str| TaskEvent::ExecutionCreated {
        chat: None,
        execution: id.into(),
        project: "api".into(),
        orchestration: "dev".into(),
        origin: None,
    };
    let record = replay(vec![created(), run("first"), run("second")])
        .record
        .unwrap();
    let leads = |first: Option<S>, second: Option<S>| {
        let (id, status) = record
            .leading_execution(|e| if e.as_str() == "first" { first } else { second })
            .unwrap();
        (id.to_string(), status)
    };
    let is = |id: &str, status| (id.to_owned(), status);
    // The older one still works: the task is not done.
    assert_eq!(
        leads(Some(S::Running), Some(S::Succeeded)),
        is("first", S::Running)
    );
    assert_eq!(
        leads(Some(S::WaitingReview), Some(S::Running)),
        is("first", S::WaitingReview)
    );
    assert_eq!(
        leads(Some(S::Paused), Some(S::Running)),
        is("second", S::Running)
    );
    // Equal, or both over: the most recent.
    assert_eq!(
        leads(Some(S::Running), Some(S::Running)),
        is("second", S::Running)
    );
    assert_eq!(
        leads(Some(S::Interrupted), Some(S::Succeeded)),
        is("second", S::Succeeded)
    );
    // Without a known state, only the latest counts as queued.
    assert_eq!(leads(None, None), is("second", S::Queued));
    assert_eq!(leads(None, Some(S::Failed)), is("second", S::Failed));
}

#[test]
fn proposals_wait_until_resolved() {
    let proposed = |id: &str| TaskEvent::TaskProposed {
        proposal: id.into(),
        execution: "e1".into(),
        title: format!("Proposal {id}"),
        description: String::new(),
        success_criteria: vec![],
        proposed_by: "reviewer".into(),
        step: "review".into(),
    };
    let state = replay(vec![
        created(),
        proposed("p1"),
        proposed("p2"),
        TaskEvent::TaskProposalResolved {
            proposal: "p1".into(),
            accepted_as: Some("t1".into()),
        },
    ]);
    assert_eq!(state.proposals.keys().collect::<Vec<_>>(), vec!["p2"]);
    assert_eq!(state.proposals["p2"].proposed_by, "reviewer");
}

#[test]
fn a_task_does_not_wait_for_itself() {
    let record = replay(vec![
        created(),
        TaskEvent::TaskDependencyAdded {
            depends_on: "t".into(),
        },
        TaskEvent::TaskDependencyAdded {
            depends_on: "a".into(),
        },
        TaskEvent::TaskDependencyAdded {
            depends_on: "b".into(),
        },
        TaskEvent::TaskDependencyRemoved {
            depends_on: "a".into(),
        },
    ])
    .record
    .unwrap();
    assert_eq!(record.depends_on, BTreeSet::from(["b".into()]));
}

#[test]
fn closing_withdraws_the_scheduled_launch() {
    let at: Timestamp = "2030-01-01T08:00:00Z".parse().unwrap();
    let mut events = vec![
        created(),
        TaskEvent::LaunchScheduled {
            at,
            orchestration: "default".into(),
            mode: WorkMode::Worktree,
            repos: None,
            end: None,
            points: vec![],
            agent_review: false,
            code: vec![],
        },
    ];
    assert_eq!(replay(events.clone()).scheduled.unwrap().at, at);
    events.push(TaskEvent::TaskClosed);
    let closed = replay(events.clone());
    assert!(closed.scheduled.is_none());
    assert!(closed.record.unwrap().is_closed());
    events.push(TaskEvent::TaskReopened);
    assert!(!replay(events).record.unwrap().is_closed());
}

#[test]
fn a_task_stays_pinned_until_the_human_unpins_it() {
    let pinned = |events: Vec<TaskEvent>| {
        let events = [vec![created()], events].concat();
        replay(events).record.unwrap().pinned_at.is_some()
    };
    assert!(!pinned(vec![]));
    assert!(pinned(vec![TaskEvent::TaskPinned, TaskEvent::TaskClosed]));
    assert!(!pinned(vec![
        TaskEvent::TaskPinned,
        TaskEvent::TaskUnpinned
    ]));
}

#[test]
fn a_task_put_aside_wakes_up_when_the_human_acts_on_it() {
    let snoozed = |more: Vec<TaskEvent>| {
        let events = [
            vec![created(), TaskEvent::TaskSnoozed { until: None }],
            more,
        ]
        .concat();
        replay(events).record.unwrap().snoozed_at.is_some()
    };
    let run = |origin| TaskEvent::ExecutionCreated {
        chat: None,
        execution: "run".into(),
        project: "api".into(),
        orchestration: "dev".into(),
        origin,
    };
    let message = |by| TaskEvent::MessagePosted {
        id: "m1".into(),
        by,
        text: "Go on".into(),
        to_sort: false,
    };
    let until = Some(Timestamp::UNIX_EPOCH);
    let record = |more: Vec<TaskEvent>| {
        let events = [vec![created(), TaskEvent::TaskSnoozed { until }], more].concat();
        replay(events).record.unwrap()
    };
    assert_eq!(record(vec![]).snoozed_until, until);
    assert_eq!(record(vec![TaskEvent::TaskUnsnoozed]).snoozed_until, None);
    // Written before a time could be chosen.
    let old: TaskEvent = serde_json::from_str(r#"{"type":"task_snoozed"}"#).unwrap();
    assert_eq!(old, TaskEvent::TaskSnoozed { until: None });
    assert!(snoozed(vec![]));
    assert!(snoozed(vec![message(Actor::Concierge)]));
    for act in [
        TaskEvent::TaskUnsnoozed,
        TaskEvent::TaskClosed,
        run(None),
        message(Actor::Human),
    ] {
        assert!(!snoozed(vec![act.clone()]), "{act:?}");
    }
}
