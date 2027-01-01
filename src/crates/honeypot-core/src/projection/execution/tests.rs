use super::*;
use crate::event::{HumanAnswer, PermissionDecision};
use crate::projection::test_util::envelopes;
use crate::{Actor, KanbanColumn};

fn started() -> ExecutionEvent {
    ExecutionEvent::Started {
        task: "t".into(),
        resolved_config: serde_json::json!({"steps": ["spec"]}),
    }
}

fn running() -> ExecutionEvent {
    ExecutionEvent::StatusChanged {
        status: ExecutionStatus::Running,
        reason: None,
    }
}

fn ask(kind: HumanRequestKind) -> ExecutionEvent {
    ExecutionEvent::HumanRequested {
        request: "r".into(),
        step: "spec".into(),
        kind,
        prompt: "?".into(),
        agent: None,
        options: Vec::new(),
        missing: Vec::new(),
    }
}

fn column(events: Vec<ExecutionEvent>) -> KanbanColumn {
    let state = ExecutionState::replay(&envelopes(events));
    KanbanColumn::from_execution(Some(state.status()))
}

#[test]
fn an_agent_that_works_after_the_end_of_its_run_is_remembered() {
    let agent = |status| ExecutionEvent::AgentStatusChanged {
        step: "work".into(),
        agent: "dev-1".into(),
        status,
    };
    let session = || ExecutionEvent::AgentSessionStarted {
        step: "work".into(),
        agent: "dev-1".into(),
        name: "dev".into(),
        harness: crate::HarnessKind::Claude,
        model: None,
        account: None,
        handover: false,
    };
    let ends = || ExecutionEvent::StatusChanged {
        status: ExecutionStatus::Succeeded,
        reason: None,
    };
    let resumed = |events| {
        ExecutionState::replay(&envelopes(events))
            .resumed_at
            .is_some()
    };
    let work = || {
        vec![
            started(),
            running(),
            session(),
            agent(AgentRunStatus::Running),
            agent(AgentRunStatus::Succeeded),
            ends(),
        ]
    };
    assert!(!resumed(work()));
    // A late end is not a return to work.
    let mut late = work();
    late.push(agent(AgentRunStatus::Succeeded));
    assert!(!resumed(late));
    let mut again = work();
    again.push(session());
    assert!(resumed(again.clone()));
    // The run itself ended again since.
    again.extend([running(), ends()]);
    assert!(!resumed(again));
}

#[test]
fn a_review_is_held_while_an_agent_works_again_after_its_step() {
    let step = |state| ExecutionEvent::StepStateChanged {
        step: "work".into(),
        state,
        reason: None,
    };
    let agent = |status| ExecutionEvent::AgentStatusChanged {
        step: "work".into(),
        agent: "dev-1".into(),
        status,
    };
    let registered = ExecutionEvent::AgentRegistered {
        step: "work".into(),
        agent: "dev-1".into(),
        name: "dev".into(),
        role: crate::AgentRole::StepAgent,
        repo: None,
        parent: None,
        label: None,
        worktree: None,
        key: None,
        prompt: None,
        optional: false,
        early_result: false,
        worker: false,
        runs_on: Default::default(),
    };
    let mut events = vec![
        started(),
        running(),
        step(StepState::Running),
        registered,
        agent(AgentRunStatus::Running),
        ask(HumanRequestKind::Review),
    ];
    // Beside a step that still runs, a review is for the human at once.
    assert_eq!(column(events.clone()), KanbanColumn::ToReview);
    events.push(agent(AgentRunStatus::Succeeded));
    events.push(step(StepState::Succeeded));
    assert_eq!(column(events.clone()), KanbanColumn::ToReview);
    // The human writes to it: it works again, then it is over.
    for status in [AgentRunStatus::Queued, AgentRunStatus::Running] {
        events.push(agent(status));
        assert_eq!(column(events.clone()), KanbanColumn::InProgress);
    }
    let mut question = events.clone();
    question.push(ask(HumanRequestKind::Question));
    assert_eq!(column(question), KanbanColumn::WaitingAnswer);
    events.push(agent(AgentRunStatus::Succeeded));
    assert_eq!(column(events), KanbanColumn::ToReview);
}

#[test]
fn kanban_mapping_follows_spec_section_8() {
    assert_eq!(column(vec![started()]), KanbanColumn::InProgress);
    assert_eq!(column(vec![started(), running()]), KanbanColumn::InProgress);
    assert_eq!(
        column(vec![started(), running(), ask(HumanRequestKind::Review)]),
        KanbanColumn::ToReview
    );
    for kind in [
        HumanRequestKind::Question,
        HumanRequestKind::AskHuman,
        HumanRequestKind::LoopMax,
        HumanRequestKind::StepFailure,
    ] {
        assert_eq!(
            column(vec![started(), running(), ask(kind)]),
            KanbanColumn::WaitingAnswer,
            "{kind:?}"
        );
    }
    let permission = ExecutionEvent::PermissionRequested {
        request: "p".into(),
        step: "spec".into(),
        agent: "dev".into(),
        tool: "Bash".into(),
        input: serde_json::json!({"command": "rm -rf target"}),
    };
    assert_eq!(
        column(vec![started(), running(), permission.clone()]),
        KanbanColumn::WaitingAnswer
    );
    // A question beats a review gate: work is blocked.
    assert_eq!(
        column(vec![
            started(),
            running(),
            ask(HumanRequestKind::Review),
            permission.clone()
        ]),
        KanbanColumn::WaitingAnswer
    );
    // Answering removes the request.
    assert_eq!(
        column(vec![
            started(),
            running(),
            permission,
            ExecutionEvent::PermissionAnswered {
                request: "p".into(),
                decision: PermissionDecision::AllowOnce,
                device: None,
            }
        ]),
        KanbanColumn::InProgress
    );
    assert_eq!(
        column(vec![
            started(),
            running(),
            ask(HumanRequestKind::Review),
            ExecutionEvent::HumanAnswered {
                request: "r".into(),
                answer: HumanAnswer::Approve { comment: None },
                by: Actor::Human,
                source: None,
                device: None,
                message: None,
            },
            ExecutionEvent::StatusChanged {
                status: ExecutionStatus::Succeeded,
                reason: None,
            }
        ]),
        KanbanColumn::Done
    );
    // Paused for quota wins over a pending question.
    assert_eq!(
        column(vec![
            started(),
            ask(HumanRequestKind::Question),
            ExecutionEvent::StatusChanged {
                status: ExecutionStatus::PausedQuota,
                reason: Some("claude quota".into()),
            }
        ]),
        KanbanColumn::PausedQuota
    );
    // Explicit waiting status without a request is honored.
    assert_eq!(
        column(vec![
            started(),
            ExecutionEvent::StatusChanged {
                status: ExecutionStatus::WaitingAnswer,
                reason: None,
            }
        ]),
        KanbanColumn::WaitingAnswer
    );
}

#[test]
fn human_pause_wins_and_withdrawn_requests_leave() {
    let paused = ExecutionEvent::StatusChanged {
        status: ExecutionStatus::Paused,
        reason: None,
    };
    let state = ExecutionState::replay(&envelopes(vec![
        started(),
        running(),
        ask(HumanRequestKind::Question),
        paused,
    ]));
    assert_eq!(state.status(), ExecutionStatus::Paused);
    assert_eq!(
        KanbanColumn::from_execution(Some(state.status())),
        KanbanColumn::InProgress
    );
    let state = ExecutionState::replay(&envelopes(vec![
        started(),
        running(),
        ask(HumanRequestKind::Question),
        ExecutionEvent::RequestsWithdrawn {
            requests: vec!["r".into()],
            reason: Some("step cancelled".into()),
        },
        ExecutionEvent::Rewound {
            to: "spec".into(),
            forced: false,
        },
    ]));
    assert!(state.pending.is_empty());
    assert_eq!(state.status(), ExecutionStatus::Running);
    assert_eq!(state.rewinds.len(), 1);
}

#[test]
fn records_steps_artifacts_and_checkpoints() {
    let state = ExecutionState::replay(&envelopes(vec![
        started(),
        ExecutionEvent::StepStateChanged {
            step: "spec".into(),
            state: StepState::Running,
            reason: None,
        },
        ExecutionEvent::Checkpoint {
            step: "spec".into(),
            repo: "app".into(),
            git_ref: "refs/honeypot/e/spec".into(),
        },
        ExecutionEvent::ArtifactWritten {
            step: "spec".into(),
            name: "spec.md".into(),
        },
        ExecutionEvent::ArtifactWritten {
            step: "spec".into(),
            name: "spec.md".into(),
        },
        ExecutionEvent::StepStateChanged {
            step: "spec".into(),
            state: StepState::Succeeded,
            reason: None,
        },
        ExecutionEvent::CheckpointRestored {
            step: "spec".into(),
            repo: "app".into(),
            git_ref: "refs/honeypot/e/spec".into(),
            safety_ref: Some("refs/honeypot/e/safety-1".into()),
        },
    ]));
    assert_eq!(state.task, Some(TaskId::from("t")));
    assert_eq!(
        state.steps[&StepId::from("spec")].state,
        StepState::Succeeded
    );
    assert_eq!(state.artifacts.len(), 1);
    assert_eq!(state.artifacts[0].seq, 5);
    assert_eq!(state.checkpoints.len(), 1);
    assert_eq!(state.restores.len(), 1);
}

#[test]
fn step_times_follow_its_runs() {
    let step = |state| ExecutionEvent::StepStateChanged {
        step: "build".into(),
        state,
        reason: None,
    };
    let events = envelopes(vec![
        started(),                     // 1
        step(StepState::Queued),       // 2
        step(StepState::Running),      // 3
        step(StepState::WaitingHuman), // 4
        step(StepState::Running),      // 5
        step(StepState::Succeeded),    // 6
        step(StepState::Running),      // 7: a second loop turn
    ]);
    let at = |seq: usize| events[seq - 1].ts;
    let record =
        |n: usize| ExecutionState::replay(&events[..n]).steps[&StepId::from("build")].clone();

    assert_eq!(record(2).started_at, None);
    assert_eq!(record(4).started_at, Some(at(3)));
    assert_eq!(record(4).ended_at, None);
    let done = record(6);
    assert_eq!(done.started_at, Some(at(3)));
    assert_eq!(done.ended_at, Some(at(6)));
    let again = record(7);
    assert_eq!(again.started_at, Some(at(7)));
    assert_eq!(again.ended_at, None);
}
