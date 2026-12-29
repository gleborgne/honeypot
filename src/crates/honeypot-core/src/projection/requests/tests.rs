use serde_json::json;

use super::*;
use crate::projection::{
    ExecutionState, Projection, run_thread,
    test_util::{Agents, agent_journal},
};
use crate::{MessageDelivery, Progress};

fn report(agent: &str, current: u32) -> Progress {
    Progress::reported(
        current,
        None,
        Some(2),
        vec![format!("Edit {agent}"), format!("Check {agent}")],
        None,
    )
}

fn human(j: &mut Agents) {
    j.events.push(ExecutionEvent::HumanMessage {
        agent: "dev".into(),
        step: "build".into(),
        id: "request".into(),
        text: "Change the menu too".into(),
        attachments: Vec::new(),
        delivery: MessageDelivery::Immediate,
        by: Actor::Human,
    });
}

#[test]
fn the_latest_request_hides_an_old_plan_even_before_the_turn_starts() {
    let events = agent_journal(|j| {
        j.agent("dev", None);
        j.progress("dev", report("dev", 1));
        j.write("dev", "old.rs");
        human(j);
        j.events.push(ExecutionEvent::AgentPlanReset {
            agent: "dev".into(),
            step: "build".into(),
            message: "request".into(),
        });
        j.call("dev", "read", "Read", json!({ "path": "menu.rs" }));
    });
    let execution = "run".into();
    let read = |events: &[EventEnvelope<ExecutionEvent>]| {
        let state = ExecutionState::replay(events);
        let run = RunRequests::of(&execution, &state);
        task_requests(
            "Initial request",
            events[0].ts,
            &run_thread(&execution, events),
            &[run],
            None,
        )
        .unwrap()
    };
    let awaiting_reset = read(&events[..events.len() - 2]);
    assert!(awaiting_reset.main.is_none());
    assert_eq!(awaiting_reset.earlier[0].text, "Initial request");
    let started = read(&events);
    assert_eq!(started.text, "Change the menu too");
    let plan = started.main.unwrap().plan;
    assert!(plan.steps.is_empty());
    assert_eq!(plan.action.unwrap().target.as_deref(), Some("menu.rs"));
}

#[test]
fn legacy_journals_split_delivered_requests_and_keep_known_results() {
    let mut events = agent_journal(|j| {
        j.agent("dev", None);
        j.progress("dev", report("dev", 1));
        j.progress("dev", report("dev", 2));
        human(j);
        j.progress(
            "dev",
            Progress::reported(1, Some("Test the menu".into()), None, Vec::new(), None),
        );
        j.status("dev", AgentRunStatus::Succeeded);
    });
    events.iter_mut().for_each(|entry| entry.v = 3);
    let state = ExecutionState::replay(&events);
    let execution = "run".into();
    let run = RunRequests::of(&execution, &state);
    let summary = task_requests(
        "Initial request",
        events[0].ts,
        &run_thread(&execution, &events),
        &[run],
        None,
    )
    .unwrap();
    let plan = summary.main.unwrap().plan;
    assert!(plan.finished);
    assert_eq!(completed_results(&plan), ["Test the menu"]);
    assert_eq!(summary.earlier[0].results, ["Edit dev"]);
}

#[test]
fn step_evidence_stays_with_its_agent_and_between_reports() {
    let events = agent_journal(|j| {
        j.agent("dev", None);
        j.agent("review", Some("dev"));
        j.progress("dev", report("dev", 1));
        j.progress("review", report("review", 1));
        j.write("dev", "menu.rs");
        j.write("review", "review.rs");
        j.call("dev", "attempt", "Edit", json!({"file_path": "attempt.rs"}));
        j.progress("dev", report("dev", 1));
        j.says("dev", "Menu is in place.");
        let before = report("dev", 1);
        let mut next = report("dev", 2);
        assert!(next.record_result(Some(&before), "Menu added".into()));
        j.progress("dev", next);
        j.shell("dev", "cargo test", "", false);
        j.call(
            "dev",
            "check",
            "mcp__honeypot__run_check",
            json!({"check": "tests"}),
        );
        j.result("dev", "check", json!({"passed": true}), false);
    });
    let execution = "run".into();
    let state = ExecutionState::replay(&events);
    let work = task_requests(
        "Initial request",
        events[0].ts,
        &[],
        &[RunRequests::of(&execution, &state)],
        None,
    )
    .unwrap();
    assert_eq!(work.team.len(), 1);
    let plan = work.main.unwrap().plan;
    assert_eq!(completed_results(&plan), ["Menu added"]);
    let first = &plan.steps[0];
    assert!(first.end.unwrap().seq - first.start.unwrap().seq > 5);
    let evidence = step_evidence(&events, "dev", first);
    assert_eq!(
        evidence
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>(),
        ["menu.rs", "Menu is in place."]
    );
    let evidence = step_evidence(&events, "dev", &plan.steps[1]);
    assert_eq!(evidence[0].kind, EvidenceKind::Command);
    assert_eq!(evidence[1].kind, EvidenceKind::Check);
    assert_eq!(evidence[1].passed, Some(true));
}
