use super::*;
use crate::projection::test_util::envelopes;
use crate::{Actor, AgentRef, DocumentKind, ItemSpec, ItemStatus};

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
fn documents_keep_their_items_across_versions() {
    let me = Actor::Agent(AgentRef {
        execution: "e1".into(),
        agent: "auditor-1".into(),
    });
    let dev = AgentRef {
        execution: "e1".into(),
        agent: "dev-1".into(),
    };
    let item = |id: &str, title: &str| ItemSpec {
        id: id.into(),
        title: title.into(),
        severity: Some("high".into()),
    };
    let published = |version, items| TaskEvent::DocumentPublished {
        document: "audit".into(),
        kind: DocumentKind::Audit,
        title: "Audit".into(),
        summary: format!("Version {version}"),
        version,
        by: me.clone(),
        items,
    };
    let updated = |status, by: &Actor, agent: Option<&AgentRef>| TaskEvent::ItemUpdated {
        document: "audit".into(),
        item: "F1".into(),
        status,
        by: by.clone(),
        note: None,
        agent: agent.cloned(),
    };
    let state = replay(vec![
        created(),
        published(1, vec![item("F1", "Slow query"), item("F2", "Big images")]),
        updated(ItemStatus::Doing, &me, Some(&dev)),
        updated(ItemStatus::Done, &Actor::Agent(dev.clone()), None),
        TaskEvent::ItemCommented {
            document: "audit".into(),
            item: "F1".into(),
            text: "Nice".into(),
            by: Actor::Human,
        },
        published(2, vec![item("F1", "Slow login query")]),
    ]);
    let audit = &state.documents["audit"];
    assert_eq!((audit.version, audit.summary.as_str()), (2, "Version 2"));
    assert_eq!(audit.items.len(), 2, "a dropped line is not a dropped item");
    let f1 = audit.item("F1").unwrap();
    assert_eq!(
        (f1.title.as_str(), f1.status),
        ("Slow login query", ItemStatus::Done)
    );
    assert_eq!(f1.agent.as_ref(), Some(&dev));
    assert_eq!(f1.done_by, Some(Actor::Agent(dev)));
    assert_eq!(f1.log.len(), 3);
    let counts = audit.counts();
    assert_eq!((counts.total, counts.todo, counts.handled()), (2, 1, 1));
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
