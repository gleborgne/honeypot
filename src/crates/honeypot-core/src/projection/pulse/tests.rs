use serde_json::json;

use super::*;
use crate::event::{EventEnvelope, HumanRequestKind};
use crate::projection::Projection;
use crate::projection::test_util::envelopes;
use crate::{AgentRole, ExecutionStatus, PlanStatus, PlanStep, Progress};

fn registered(agent: &str, parent: Option<&str>) -> ExecutionEvent {
    ExecutionEvent::AgentRegistered {
        step: "build".into(),
        agent: agent.into(),
        name: "dev".into(),
        role: AgentRole::StepAgent,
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

fn status(agent: &str, status: AgentRunStatus) -> ExecutionEvent {
    ExecutionEvent::AgentStatusChanged {
        step: "build".into(),
        agent: agent.into(),
        status,
    }
}

fn call(id: Option<&str>, tool: &str, input: Value) -> ExecutionEvent {
    ExecutionEvent::ToolCall {
        step: "build".into(),
        agent: "dev-1".into(),
        tool: tool.into(),
        input,
        call_id: id.map(str::to_owned),
    }
}

fn result(id: &str, output: Value, is_error: bool) -> ExecutionEvent {
    ExecutionEvent::ToolResult {
        step: "build".into(),
        agent: "dev-1".into(),
        call_id: id.into(),
        output,
        is_error,
        attachments: Vec::new(),
    }
}

fn turn_over() -> ExecutionEvent {
    ExecutionEvent::AgentTurnStopped {
        step: "build".into(),
        agent: "dev-1".into(),
        waiting: Vec::new(),
    }
}

/// `dev-1` runs, then `events`.
fn journal(events: Vec<ExecutionEvent>) -> Vec<EventEnvelope<ExecutionEvent>> {
    let start = [
        registered("dev-1", None),
        status("dev-1", AgentRunStatus::Running),
    ];
    envelopes(start.into_iter().chain(events).collect())
}

fn pulse(events: Vec<ExecutionEvent>) -> AgentPulse {
    ExecutionState::replay(&journal(events)).agents["dev-1"]
        .pulse
        .clone()
}

#[test]
fn large_turns_count_only_steps_reported_in_that_turn() {
    let report = ExecutionEvent::AgentProgress {
        step: "build".into(),
        agent: "dev-1".into(),
        label: None,
        progress: Progress {
            current: 1,
            step: Some("Check the output".into()),
            ..Progress::default()
        },
    };
    let actions = |n| std::iter::repeat_with(|| call(None, "Read", json!({}))).take(n);
    let mut events = Vec::new();
    events.extend(actions(9));
    events.push(turn_over());
    events.extend(actions(5));
    events.push(report);
    events.push(ExecutionEvent::AgentError {
        step: "build".into(),
        agent: "dev-1".into(),
        message: "A non-terminal error".into(),
    });
    events.extend(actions(5));
    events.push(turn_over());
    events.extend(actions(12));
    events.push(turn_over());
    events.extend(actions(11));
    let tracking = pulse(events).tracking;
    assert_eq!(
        (tracking.large_turns_with_step, tracking.large_turns),
        (1, 2)
    );
}

fn running(pulse: &AgentPulse) -> Vec<&str> {
    pulse.actions.iter().map(|a| a.call.as_str()).collect()
}

#[test]
fn calls_that_overlap_end_one_by_one() {
    let mut events = vec![
        call(Some("a"), "Bash", json!({"command": "cargo test\n--all"})),
        call(Some("b"), "Read", json!({"file_path": "src/a.rs"})),
    ];
    let both = pulse(events.clone());
    assert_eq!(running(&both), ["a", "b"]);
    assert_eq!(both.actions[0].target.as_deref(), Some("cargo test"));
    // The text of a command does not make it a check.
    assert_eq!(both.actions[0].activity, Activity::Unknown);
    assert_eq!(both.actions[1].activity, Activity::Exploring);
    events.push(result("b", json!("text"), false));
    let one = pulse(events.clone());
    assert_eq!(running(&one), ["a"]);
    assert_eq!(one.check, None);
    assert_eq!(one.outcome_at, None, "a read is no result");
    events.push(turn_over());
    assert!(pulse(events).actions.is_empty());
}

#[test]
fn a_background_command_is_an_action_until_it_ends() {
    let changed = |status| {
        ExecutionEvent::BackgroundCommandChanged(BackgroundCommandChanged {
            step: "build".into(),
            agent: "dev-1".into(),
            command: BackgroundCommand {
                id: "b1".into(),
                kind: BackgroundKind::Command,
                description: "Runs the tests".into(),
                status,
            },
        })
    };
    let mut events = vec![
        call(Some("a"), "Bash", json!({"command": "cargo test"})),
        changed(BackgroundStatus::Running),
        result("a", json!("runs in the background"), false),
    ];
    let runs = pulse(events.clone());
    assert_eq!(running(&runs), ["b1"]);
    assert_eq!(runs.actions[0].target.as_deref(), Some("Runs the tests"));
    events.push(changed(BackgroundStatus::Done));
    assert!(pulse(events).actions.is_empty());
}

#[test]
fn an_edit_is_an_attempt_until_its_result() {
    let edit = |id: &str, path: &str| call(Some(id), "Edit", json!({ "file_path": path }));
    let outcomes = |events| -> Vec<(String, FileOutcome)> {
        pulse(events)
            .files
            .into_iter()
            .map(|f| (f.path, f.outcome))
            .collect()
    };
    let mut events = vec![edit("a", "a.rs"), edit("b", "b.rs")];
    assert_eq!(
        outcomes(events.clone()),
        [
            ("a.rs".to_owned(), FileOutcome::Attempted),
            ("b.rs".to_owned(), FileOutcome::Attempted)
        ]
    );
    events.push(result("b", json!("no match"), true));
    events.push(result("a", json!("ok"), false));
    assert_eq!(
        outcomes(events.clone()),
        [
            ("b.rs".to_owned(), FileOutcome::Failed),
            ("a.rs".to_owned(), FileOutcome::Confirmed)
        ]
    );
    // A later failure does not undo the change.
    events.push(edit("c", "a.rs"));
    events.push(result("c", json!("no match"), true));
    assert_eq!(outcomes(events)[1].1, FileOutcome::Confirmed);
}

#[test]
fn a_deleted_file_is_a_changed_file() {
    let input = json!({"file_path": "src/old.rs"});
    let pulse = pulse(vec![
        call(Some("a"), "Delete", input),
        result("a", json!("completed"), false),
        // A patch on several files: its harness does not say which.
        call(
            Some("b"),
            "apply_patch",
            json!({"patchText": "*** Begin Patch"}),
        ),
    ]);
    let files: Vec<_> = pulse.files.iter().map(|f| (&*f.path, f.outcome)).collect();
    assert_eq!(files, [("src/old.rs", FileOutcome::Confirmed)]);
    assert_eq!(pulse.actions[0].activity, Activity::Editing);
    assert_eq!(pulse.actions[0].target, None);
}

#[test]
fn only_a_check_of_the_project_is_a_check() {
    let check = |output: Value, failed| {
        pulse(vec![
            call(
                Some("a"),
                "mcp__honeypot__run_check",
                json!({"check": "test"}),
            ),
            result("a", output, failed),
        ])
        .check
        .map(|c| (c.name, c.passed))
    };
    let named = |passed| Some(("test".to_owned(), passed));
    let text = r#"{"passed":true,"exit_code":0,"output":""}"#;
    assert_eq!(
        check(json!([{"type": "text", "text": text}]), false),
        named(true)
    );
    assert_eq!(check(json!(text), false), named(true));
    // The end of a long answer is cut in the journal.
    let cut = "{\"passed\": false, \"output\": \"error[E0\n[…]";
    assert_eq!(check(json!(cut), false), named(false));
    assert_eq!(check(json!("unknown check"), true), None);
    assert_eq!(check(json!("all passed"), false), None);
    // The `run_check` of another server is not ours.
    let other = pulse(vec![
        call(Some("a"), "mcp__other__run_check", json!({"check": "test"})),
        result("a", json!(text), false),
    ]);
    assert_eq!(other.check, None);
}

#[test]
fn the_lists_are_bounded_and_say_so() {
    let extra = 3;
    let mut events: Vec<_> = (0..MAX_ACTIONS + extra)
        .map(|n| {
            call(
                Some(&format!("c{n}")),
                "Write",
                json!({"path": format!("{n}.rs")}),
            )
        })
        .collect();
    let full = pulse(events.clone());
    assert_eq!(full.actions.len(), MAX_ACTIONS);
    assert_eq!(full.more_actions, extra as u32);
    assert_eq!(full.files.len(), MAX_FILES);
    assert!(full.more_files);
    assert_eq!(
        full.files.last().unwrap().path,
        format!("{}.rs", MAX_ACTIONS + extra - 1)
    );
    events.push(result(&format!("c{MAX_ACTIONS}"), json!("ok"), false));
    assert_eq!(pulse(events).more_actions, extra as u32 - 1);
}

#[test]
fn a_harness_without_call_ids_is_partly_seen() {
    let seen = pulse(vec![
        call(None, "Frobnicate", json!({})),
        call(Some("a"), "Frobnicate", json!({})),
    ]);
    assert!(seen.partial);
    assert_eq!(seen.actions[0].activity, Activity::Unknown);
    assert_eq!(seen.actions[0].tool, "Frobnicate");
}

#[test]
fn a_report_that_changes_nothing_is_still_a_report() {
    let progress = |steps| ExecutionEvent::AgentProgress {
        step: "build".into(),
        agent: "dev-1".into(),
        progress: Progress {
            current: 1,
            steps,
            ..Progress::default()
        },
        label: None,
    };
    let native = vec![PlanStep {
        result: None,
        title: "Read".into(),
        status: PlanStatus::InProgress,
    }];
    let events = vec![
        progress(native),
        call(Some("a"), "report_progress", json!({"current": 1})),
        result("a", json!("ok"), false),
    ];
    let times: Vec<_> = journal(events.clone()).iter().map(|e| e.ts).collect();
    let seen = pulse(events);
    let plan = seen.plan.unwrap();
    assert_eq!((plan.source, plan.revision), (PlanSource::Native, 1));
    assert_eq!(plan.changed_at, times[2]);
    assert_eq!(seen.reported_at, Some(times[4]));
    assert_eq!(seen.outcome_at, None, "a report is no result");
}

#[test]
fn live_and_replayed_states_are_the_same() {
    let events = journal(vec![
        call(Some("a"), "Edit", json!({"file_path": "a.rs"})),
        result("a", json!("ok"), false),
        call(Some("b"), "Bash", json!({"command": "ls"})),
        registered("dev-2", Some("dev-1")),
        ExecutionEvent::HumanMessage {
            step: "build".into(),
            agent: "dev-1".into(),
            id: "m1".into(),
            text: "hi".into(),
            attachments: Vec::new(),
            delivery: crate::event::MessageDelivery::Immediate,
            by: crate::Actor::Human,
        },
    ]);
    let mut live = ExecutionState::default();
    for event in &events {
        live.apply(event);
        // A snapshot taken at any time goes on the same way.
        live = serde_json::from_value(serde_json::to_value(&live).unwrap()).unwrap();
    }
    assert_eq!(live, ExecutionState::replay(&events));
    // What others do, and what a human writes to it, is not its activity.
    let pulse = &live.agents["dev-1"].pulse;
    assert_eq!((pulse.seen_seq, pulse.seen_at), (5, Some(events[4].ts)));
}

#[test]
fn a_picture_is_a_sign_of_life() {
    let events = journal(vec![ExecutionEvent::AgentImages {
        step: "build".into(),
        agent: "dev-1".into(),
        attachments: Vec::new(),
    }]);
    let pulse = &ExecutionState::replay(&events).agents["dev-1"].pulse;
    assert_eq!(pulse.seen_at, Some(events[2].ts));
}

#[test]
fn a_new_agent_with_the_same_id_starts_from_nothing() {
    let seen = pulse(vec![
        call(Some("a"), "Bash", json!({"command": "ls"})),
        registered("dev-1", None),
    ]);
    assert!(seen.actions.is_empty());
}

#[test]
fn an_interrupted_run_has_nobody_at_work() {
    for over in [ExecutionStatus::Interrupted, ExecutionStatus::Cancelled] {
        let state = ExecutionState::replay(&journal(vec![
            call(Some("a"), "Bash", json!({"command": "sleep 1"})),
            registered("dev-2", None),
            status("dev-2", AgentRunStatus::Succeeded),
            ExecutionEvent::StatusChanged {
                status: over,
                reason: None,
            },
        ]));
        assert_eq!(state.agents["dev-1"].status, AgentRunStatus::Failed);
        assert!(state.agents["dev-1"].pulse.actions.is_empty());
        assert_eq!(state.agents["dev-2"].status, AgentRunStatus::Succeeded);
    }
}

#[test]
fn a_wait_without_call_id_is_known_until_the_agent_does_anything_else() {
    let mut events = vec![
        registered("dev-2", Some("dev-1")),
        call(
            None,
            "mcp__honeypot__wait_agent",
            json!({"agent_id": "dev-2"}),
        ),
    ];
    let reason = |events: &[ExecutionEvent]| {
        ExecutionState::replay(&journal(events.to_vec()))
            .agent_wait("dev-1")
            .map(|w| w.reason)
    };
    assert_eq!(reason(&events), Some(WaitReason::Children));
    events.push(call(None, "Read", json!({"path": "a.rs"})));
    assert_eq!(reason(&events), None);
}

#[test]
fn the_reason_of_a_wait_is_known_or_absent() {
    let reason = |events: Vec<ExecutionEvent>| {
        ExecutionState::replay(&journal(events))
            .agent_wait("dev-1")
            .map(|w| (w.reason, w.agents))
    };
    let alone = |reason| Some((reason, Vec::new()));
    assert_eq!(reason(Vec::new()), None);
    assert_eq!(
        reason(vec![status("dev-1", AgentRunStatus::Queued)]),
        alone(WaitReason::Slot)
    );
    assert_eq!(
        reason(vec![status("dev-1", AgentRunStatus::WaitingSignIn)]),
        alone(WaitReason::SignIn)
    );
    let children = vec![
        registered("dev-2", Some("dev-1")),
        registered("dev-3", Some("dev-1")),
        status("dev-2", AgentRunStatus::Succeeded),
        call(Some("a"), "wait_agent", json!({"agent_id": "dev-3"})),
    ];
    assert_eq!(
        reason(children),
        Some((WaitReason::Children, vec!["dev-3".to_owned()]))
    );
    // A question wins over a sleep: only the human can end it.
    let asks = vec![
        status("dev-1", AgentRunStatus::Asleep),
        ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "build".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: "?".into(),
            agent: Some("dev-1".into()),
            options: Vec::new(),
            missing: Vec::new(),
        },
    ];
    assert_eq!(reason(asks), alone(WaitReason::Human));
    assert_eq!(
        reason(vec![status("dev-1", AgentRunStatus::Succeeded)]),
        None
    );
}

#[test]
fn its_signs_are_counted_against_its_actions() {
    let work = |id: &str| {
        [
            call(Some(id), "Bash", json!({"command": "cargo test"})),
            result(id, json!("ok"), false),
        ]
    };
    let sign = |id: &str| {
        [
            call(Some(id), "mcp__honeypot__update_item", json!({})),
            result(id, json!("ok"), false),
        ]
    };
    let mut events: Vec<_> = work("a").into_iter().chain(work("b")).collect();
    let silent = pulse(events.clone()).tracking;
    assert_eq!(
        (silent.actions, silent.signs, silent.quiet_actions),
        (2, 0, 2)
    );
    assert!(silent.quiet_since.is_some());

    // Items closed in a row are one sign, and never the last action to show.
    events.extend(sign("c").into_iter().chain(sign("d")));
    let told = pulse(events.clone());
    assert_eq!((told.tracking.actions, told.tracking.signs), (2, 1));
    assert_eq!(told.tracking.quiet_actions, 0);
    let last = told.last_action.unwrap();
    assert_eq!(last.target.as_deref(), Some("cargo test"));

    events.extend(work("e").into_iter().chain(sign("f")));
    events.push(ExecutionEvent::AgentReminded {
        step: "build".into(),
        agent: "dev-1".into(),
        actions: 15,
    });
    let tracking = pulse(events).tracking;
    assert_eq!((tracking.actions, tracking.signs), (3, 2));
    assert_eq!(tracking.reminders, 1);
}
