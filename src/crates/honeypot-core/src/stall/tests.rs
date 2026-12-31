use serde_json::json;

use super::*;
use crate::event::{EventEnvelope, EventPayload, ExecutionEvent, HumanRequestKind};
use crate::projection::Projection;
use crate::{AgentRole, ExecutionStatus};

const T0: i64 = 1_800_000_000;

/// Events at chosen times (seconds after `T0`).
struct Journal {
    events: Vec<EventEnvelope<ExecutionEvent>>,
}

impl Journal {
    fn new() -> Self {
        Self { events: Vec::new() }
    }

    fn at(&mut self, secs: i64, event: ExecutionEvent) -> &mut Self {
        self.events.push(EventEnvelope {
            v: ExecutionEvent::SCHEMA_VERSION,
            seq: self.events.len() as u64 + 1,
            ts: Timestamp::from_second(T0 + secs).unwrap(),
            event,
        });
        self
    }

    fn state(&self) -> ExecutionState {
        ExecutionState::replay(&self.events)
    }

    fn alerts(&self, now_secs: i64) -> Vec<StallAlert> {
        stall_alerts(
            &ExecutionId::from("e1"),
            &self.state(),
            Timestamp::from_second(T0 + now_secs).unwrap(),
            &StallThresholds::default(),
        )
    }

    fn rules(&self, now_secs: i64) -> Vec<StallRule> {
        self.alerts(now_secs).iter().map(|a| a.rule).collect()
    }
}

fn config() -> Value {
    json!({ "root": { "steps": [
        { "id": "spec", "type": "agent", "agent": { "name": "analyst" } },
        { "id": "build", "type": "action", "action": "run_checks" },
        { "id": "fix", "type": "loop", "max_iterations": 3,
          "until": [{ "verdict": { "from": "reviewer", "equals": "approved" } }],
          "steps": [
            { "id": "dev", "type": "agent", "agent": { "name": "dev" } },
            { "id": "review", "type": "agent", "agent": { "name": "reviewer" } }
          ] },
        { "id": "repeat", "type": "loop", "max_iterations": 2, "until": [],
          "steps": [{ "id": "again", "type": "agent", "agent": { "name": "dev" } }] },
        { "id": "sub", "type": "orchestration", "scope": { "steps": [
            { "id": "lead", "type": "supervised", "supervisor": { "name": "boss" } }
        ] } }
    ] } })
}

fn started() -> ExecutionEvent {
    ExecutionEvent::Started {
        task: "t".into(),
        resolved_config: config(),
    }
}

fn status(status: ExecutionStatus) -> ExecutionEvent {
    ExecutionEvent::StatusChanged {
        status,
        reason: None,
    }
}

fn step(id: &str, state: StepState, reason: Option<&str>) -> ExecutionEvent {
    ExecutionEvent::StepStateChanged {
        step: id.into(),
        state,
        reason: reason.map(str::to_owned),
    }
}

fn register(step: &str, agent: &str, name: &str) -> ExecutionEvent {
    ExecutionEvent::AgentRegistered {
        step: step.into(),
        agent: agent.into(),
        name: name.into(),
        role: AgentRole::StepAgent,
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
    }
}

fn agent_status(step: &str, agent: &str, status: AgentRunStatus) -> ExecutionEvent {
    ExecutionEvent::AgentStatusChanged {
        step: step.into(),
        agent: agent.into(),
        status,
    }
}

fn call(step: &str, id: &str, tool: &str) -> ExecutionEvent {
    ExecutionEvent::ToolCall {
        step: step.into(),
        agent: "dev-1".into(),
        tool: tool.into(),
        input: json!({}),
        call_id: Some(id.into()),
    }
}

fn said(step: &str, agent: &str) -> ExecutionEvent {
    ExecutionEvent::AgentMessage {
        step: step.into(),
        agent: agent.into(),
        text: "still here".into(),
    }
}

fn result(step: &str, id: &str, output: Value, is_error: bool) -> ExecutionEvent {
    ExecutionEvent::ToolResult {
        step: step.into(),
        agent: "dev-1".into(),
        call_id: id.into(),
        output,
        is_error,
        attachments: Vec::new(),
    }
}

/// An execution whose agent step `spec` runs, last event at 0 s.
fn running_spec() -> Journal {
    let mut j = Journal::new();
    j.at(-10, started())
        .at(-9, status(ExecutionStatus::Running))
        .at(-8, step("spec", StepState::Running, None))
        .at(-7, register("spec", "analyst-1", "analyst"))
        .at(
            0,
            agent_status("spec", "analyst-1", AgentRunStatus::Running),
        );
    j
}

#[test]
fn no_progress_fires_at_the_threshold_only() {
    let j = running_spec();
    assert!(j.alerts(20 * 60 - 1).is_empty());
    let alerts = j.alerts(25 * 60);
    assert_eq!(alerts.len(), 1);
    let alert = &alerts[0];
    assert_eq!(alert.rule, StallRule::NoProgress);
    assert_eq!(alert.id, "e1:no_progress:analyst-1:5");
    assert_eq!(alert.step, Some(StepId::from("spec")));
    assert_eq!(alert.agent.as_deref(), Some("analyst-1"));
    assert_eq!(alert.since, Timestamp::from_second(T0).unwrap());
    assert_eq!(alert.details.minutes, Some(25));
    assert_eq!(alert.details.count, None);
}

#[test]
fn progress_gives_a_new_no_progress_id() {
    let mut j = running_spec();
    let first = j.alerts(25 * 60)[0].id.clone();
    j.at(26 * 60, said("spec", "analyst-1"));
    assert!(j.alerts(30 * 60).is_empty(), "progress clears it");
    let again = j.alerts(50 * 60);
    assert_eq!(again.len(), 1);
    assert_ne!(again[0].id, first);
}

#[test]
fn no_progress_skips_waits_queues_pauses_and_actions() {
    // A question to the human.
    let mut j = running_spec();
    j.at(
        1,
        ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "spec".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: "?".into(),
            agent: None,
            options: Vec::new(),
            missing: Vec::new(),
        },
    );
    assert!(j.rules(60 * 60).is_empty());

    // Paused for quota, paused by the human, queued.
    for s in [
        ExecutionStatus::PausedQuota,
        ExecutionStatus::Paused,
        ExecutionStatus::Queued,
        ExecutionStatus::Interrupted,
    ] {
        let mut j = running_spec();
        j.at(1, status(s));
        assert!(j.rules(60 * 60).is_empty(), "{s:?}");
    }

    // The agent waits for a scheduler slot.
    let mut j = running_spec();
    j.at(1, agent_status("spec", "analyst-1", AgentRunStatus::Queued));
    assert!(j.rules(60 * 60).is_empty());

    // A `run_checks` action runs.
    let mut j = Journal::new();
    j.at(0, started())
        .at(0, status(ExecutionStatus::Running))
        .at(0, step("build", StepState::Running, None));
    assert!(j.rules(60 * 60).is_empty());

    // A finished execution.
    let mut j = running_spec();
    j.at(1, status(ExecutionStatus::Failed));
    assert!(j.rules(60 * 60).is_empty());
}

#[test]
fn no_progress_sees_a_supervised_step_of_a_sub_orchestration() {
    let mut j = Journal::new();
    j.at(0, started())
        .at(0, status(ExecutionStatus::Running))
        .at(0, step("sub", StepState::Running, None))
        .at(0, step("sub.lead", StepState::Running, None));
    let alerts = j.alerts(21 * 60);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].step, Some(StepId::from("sub.lead")));
    assert_eq!(alerts[0].agent, None, "no agent is there yet");
}

/// The step `spec` with two agents at work, last event at 0 s.
fn two_agents() -> Journal {
    let mut j = running_spec();
    j.at(0, register("spec", "dev-1", "dev"))
        .at(0, agent_status("spec", "dev-1", AgentRunStatus::Running));
    j
}

fn asks(agent: &str) -> ExecutionEvent {
    ExecutionEvent::HumanRequested {
        request: "r".into(),
        step: "spec".into(),
        kind: HumanRequestKind::AskHuman,
        prompt: "?".into(),
        agent: Some(agent.into()),
        options: Vec::new(),
        missing: Vec::new(),
    }
}

#[test]
fn a_busy_agent_does_not_hide_a_silent_one() {
    let mut j = two_agents();
    for minute in [5, 10, 15, 20, 25] {
        j.at(minute * 60, said("spec", "dev-1"));
    }
    let alerts = j.alerts(26 * 60);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].agent.as_deref(), Some("analyst-1"));
    assert_eq!(alerts[0].details.minutes, Some(26));
    // Two silent agents: two causes, each with its own id.
    let alerts = j.alerts(50 * 60);
    assert_eq!(alerts.len(), 2);
    assert_ne!(alerts[0].id, alerts[1].id);
}

#[test]
fn the_question_of_an_agent_excuses_only_this_agent() {
    let mut j = two_agents();
    j.at(1, asks("dev-1"));
    let agents: Vec<_> = j.alerts(60 * 60).into_iter().map(|a| a.agent).collect();
    assert_eq!(agents, [Some("analyst-1".to_owned())]);
}

#[test]
fn a_tool_that_runs_for_long_has_its_own_rule() {
    let mut j = two_agents();
    j.at(60, call("spec", "c1", "Bash"))
        .at(19 * 60, said("spec", "analyst-1"));
    assert!(j.alerts(20 * 60).is_empty());
    let alerts = j.alerts(22 * 60);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].rule, StallRule::LongAction);
    assert_eq!(alerts[0].id, "e1:long_action:dev-1:8");
    assert_eq!(alerts[0].details.action.as_deref(), Some("Bash"));
    // Its result clears the alert, and the silence after it is one more occurrence.
    j.at(23 * 60, result("spec", "c1", json!("ok"), false))
        .at(23 * 60, said("spec", "analyst-1"));
    assert!(j.alerts(24 * 60).is_empty());
    assert_eq!(j.rules(50 * 60), [StallRule::NoProgress; 2]);
}

#[test]
fn an_agent_that_waits_for_its_own_is_not_stuck() {
    let mut j = two_agents();
    j.at(1, agent_status("spec", "analyst-1", AgentRunStatus::Asleep))
        .at(1, call("spec", "c1", "mcp__honeypot__wait_agent"));
    assert!(j.rules(60 * 60).is_empty());
}

fn failing_test() -> Value {
    json!("Exit code 101\ntest export::pdf_tables ... FAILED (0.42s)\nthread panicked")
}

#[test]
fn interrupted_antigravity_commands_are_inconclusive() {
    let mut j = running_spec();
    for (i, command) in [
        "cargo test --workspace",
        "cargo test -p a",
        "cargo test -p b",
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("c{i}");
        let at = 2 * i as i64 + 1;
        j.at(at, ExecutionEvent::ToolCall {
            step: "spec".into(),
            agent: "dev-1".into(),
            tool: "PowerShell".into(),
            input: json!({"command": command}),
            call_id: Some(id.clone()),
        }).at(at + 1, result("spec", &id, json!({
            "exit_code": 1,
            "output": "Command was terminated by signal or canceled.\n\nCommand output:\nrunning 13 tests"
        }), true));
    }
    assert!(j.alerts(10).is_empty(), "{:?}", j.alerts(10));
    assert!(j.state().work.tests.is_empty());
}

#[test]
fn repeated_error_counts_across_successes() {
    let mut j = running_spec();
    j.at(1, call("spec", "c1", "Bash"))
        .at(2, result("spec", "c1", failing_test(), true))
        .at(3, call("spec", "c2", "Edit"))
        .at(4, result("spec", "c2", json!("ok"), false))
        .at(5, call("spec", "c3", "Bash"))
        .at(
            6,
            result(
                "spec",
                "c3",
                json!("Exit code 101\ntest export::pdf_tables ... FAILED (1.07s)"),
                true,
            ),
        );
    assert!(!j.rules(10).contains(&StallRule::RepeatedError));
    j.at(7, call("spec", "c4", "Bash"))
        .at(8, result("spec", "c4", failing_test(), true));
    let alerts = j.alerts(10);
    let alert = alerts
        .iter()
        .find(|a| a.rule == StallRule::RepeatedError)
        .expect("repeated error");
    assert_eq!(alert.id, "e1:repeated_error:7");
    assert_eq!(alert.since, Timestamp::from_second(T0 + 2).unwrap());
    assert_eq!(alert.details.count, Some(3));
    assert_eq!(alert.agent.as_deref(), Some("dev-1"));
    assert!(alert.details.error.as_deref().unwrap().contains("FAILED"));
    // A fourth time: same alert, higher count.
    j.at(9, call("spec", "c5", "Bash"))
        .at(10, result("spec", "c5", failing_test(), true));
    let alerts = j.alerts(11);
    assert_eq!(alerts[0].id, "e1:repeated_error:7");
    assert_eq!(alerts[0].details.count, Some(4));
}

#[test]
fn repeated_error_resets_when_the_step_runs_again_or_ends() {
    let mut j = running_spec();
    for (n, t) in (1..=3).zip([1, 3, 5]) {
        let id = format!("c{n}");
        j.at(t, call("spec", &id, "Bash"))
            .at(t + 1, result("spec", &id, failing_test(), true));
    }
    assert_eq!(j.rules(10), vec![StallRule::RepeatedError]);
    let mut ended = Journal {
        events: j.events.clone(),
    };
    ended.at(11, step("spec", StepState::Succeeded, None));
    assert!(ended.rules(12).is_empty());
    // Failed, then retried: a new run counts from zero.
    j.at(11, step("spec", StepState::Failed, Some("boom")))
        .at(12, step("spec", StepState::Running, None))
        .at(13, call("spec", "c9", "Bash"))
        .at(14, result("spec", "c9", failing_test(), true));
    assert!(j.rules(15).is_empty());
}

#[test]
fn different_errors_and_tools_do_not_add_up() {
    let mut j = running_spec();
    let outputs = [
        ("Bash", json!("error: cannot find value `x` in this scope")),
        ("Bash", json!("error: mismatched types")),
        ("Edit", json!("error: cannot find value `x` in this scope")),
    ];
    for (n, (tool, out)) in outputs.into_iter().enumerate() {
        let id = format!("c{n}");
        j.at(n as i64 * 2 + 1, call("spec", &id, tool))
            .at(n as i64 * 2 + 2, result("spec", &id, out, true));
    }
    assert!(j.rules(10).is_empty());
}

#[test]
fn signatures_ignore_numbers_spacing_case_and_hashes() {
    let a = error_signature(
        "Bash",
        &json!("Exit code 1\n  Error:  Timeout after 30s in worker 0x7ffd12ab"),
    );
    let b = error_signature(
        "Bash",
        &json!("exit code 2\nerror: timeout   after 45s in worker 0x1a2b3c4d"),
    );
    assert_eq!(a, b);
    assert_eq!(a, "Bash|error: timeout after s in worker");
    assert_ne!(
        a,
        error_signature("Read", &json!("Error: Timeout after 30s"))
    );
    assert_ne!(a, error_signature("Bash", &json!("error: file not found")));
    // Content blocks and objects.
    assert_eq!(
        error_signature("X", &json!([{ "type": "text", "text": "Boom 12" }])),
        "X|boom"
    );
    assert_eq!(
        error_signature("X", &json!({ "error": "Boom 3" })),
        "X|boom"
    );
    // Long lines are cut.
    let long = "x".repeat(1000);
    assert_eq!(
        error_signature("X", &json!(long)).chars().count(),
        "X|".len() + SIGNATURE_CHARS
    );
    // The excerpt keeps the original text, shortened.
    let excerpt = error_excerpt(&json!(format!("  Error 42\n{long}")));
    assert!(excerpt.starts_with("Error 42"));
    assert_eq!(excerpt.chars().count(), ERROR_EXCERPT_CHARS);
}

fn loop_journal() -> Journal {
    let mut j = Journal::new();
    j.at(0, started())
        .at(0, status(ExecutionStatus::Running))
        .at(0, step("fix", StepState::Running, None))
        .at(1, step("fix", StepState::Running, Some("iteration 1")))
        .at(2, step("dev", StepState::Running, None))
        .at(3, step("dev", StepState::Succeeded, None))
        .at(4, step("fix", StepState::Running, Some("iteration 2")));
    j
}

#[test]
fn loop_near_max_fires_on_the_last_iteration() {
    let mut j = loop_journal();
    assert!(!j.rules(5).contains(&StallRule::LoopNearMax));
    j.at(10, step("fix", StepState::Running, Some("iteration 3")));
    let alerts = j.alerts(11);
    let alert = alerts
        .iter()
        .find(|a| a.rule == StallRule::LoopNearMax)
        .expect("loop alert");
    assert_eq!(alert.id, "e1:loop_near_max:8");
    assert_eq!(alert.step, Some(StepId::from("fix")));
    assert_eq!(alert.details.iteration, Some(3));
    assert_eq!(alert.details.max_iterations, Some(3));
    assert_eq!(alert.since, Timestamp::from_second(T0 + 10).unwrap());

    // An approved verdict during that iteration clears it.
    let mut approved = Journal {
        events: j.events.clone(),
    };
    approved.at(
        12,
        ExecutionEvent::ToolCall {
            step: "review".into(),
            agent: "reviewer-1".into(),
            tool: "mcp__honeypot__submit_verdict".into(),
            input: json!({ "verdict": "approved" }),
            call_id: Some("v".into()),
        },
    );
    assert!(!approved.rules(13).contains(&StallRule::LoopNearMax));

    // Waiting for the human at the maximum: no more alert. Turned off: none either.
    let mut waiting = Journal {
        events: j.events.clone(),
    };
    waiting.at(20, step("fix", StepState::WaitingHuman, None));
    assert!(waiting.rules(21).is_empty());
    let off = stall_alerts(
        &ExecutionId::from("e1"),
        &j.state(),
        Timestamp::from_second(T0 + 11).unwrap(),
        &StallThresholds {
            loop_near_max: false,
            ..StallThresholds::default()
        },
    );
    assert!(off.iter().all(|a| a.rule != StallRule::LoopNearMax));
}

#[test]
fn an_approval_before_the_last_iteration_does_not_count() {
    let mut j = loop_journal();
    j.at(
        5,
        ExecutionEvent::ToolCall {
            step: "review".into(),
            agent: "reviewer-1".into(),
            tool: "submit_verdict".into(),
            input: json!({ "verdict": "approved" }),
            call_id: None,
        },
    )
    .at(10, step("fix", StepState::Running, Some("iteration 3")));
    assert!(j.rules(11).contains(&StallRule::LoopNearMax));
}

#[test]
fn a_plain_repetition_never_fires() {
    let mut j = Journal::new();
    j.at(0, started())
        .at(0, status(ExecutionStatus::Running))
        .at(0, step("repeat", StepState::Running, None))
        .at(1, step("repeat", StepState::Running, Some("iteration 2")));
    assert!(!j.rules(2).contains(&StallRule::LoopNearMax));
}

#[test]
fn overdue_after_the_given_hours() {
    let at = Timestamp::from_second(T0).unwrap();
    assert!(!is_overdue(
        at,
        Timestamp::from_second(T0 + 4 * 3600 - 1).unwrap(),
        4
    ));
    assert!(is_overdue(
        at,
        Timestamp::from_second(T0 + 4 * 3600).unwrap(),
        4
    ));
}

#[test]
fn a_state_without_the_new_fields_still_loads() {
    let mut value = serde_json::to_value(running_spec().state()).unwrap();
    let map = value.as_object_mut().unwrap();
    for key in ["last_seq", "agents", "step_runs", "last_approved_seq"] {
        map.remove(key);
    }
    let state: ExecutionState = serde_json::from_value(value).unwrap();
    assert_eq!(state.last_seq, 0);
    assert!(state.step_runs.is_empty());
}
