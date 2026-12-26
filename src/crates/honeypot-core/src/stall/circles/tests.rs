use serde_json::json;

use super::*;
use crate::ExecutionEvent;
use crate::projection::Projection;
use crate::projection::test_util::{Agents, agent_journal};

const KO: &str = "Exit code 101\nerror[E0308]: mismatched types\ntest result: FAILED. 3 passed; 2 failed; 0 ignored";
const OK: &str = "test result: ok. 5 passed; 0 failed";

fn state(script: impl FnOnce(&mut Agents)) -> ExecutionState {
    ExecutionState::replay(&agent_journal(|j| {
        j.agent("dev-1", None);
        script(j);
    }))
}

fn fails(j: &mut Agents, times: usize) {
    for _ in 0..times {
        j.shell("dev-1", "cargo test", KO, true);
    }
}

fn alerts_of(state: &ExecutionState, dismissed: &BTreeSet<String>) -> Vec<StallAlert> {
    let now = Timestamp::from_second(1_800_000_100).unwrap();
    let thresholds = StallThresholds::default();
    standing_alerts(&"e1".into(), state, now, &thresholds, Some(dismissed))
}

fn alerts(script: impl FnOnce(&mut Agents)) -> Vec<StallAlert> {
    alerts_of(&state(script), &BTreeSet::new())
}

fn cause(script: impl FnOnce(&mut Agents)) -> Option<CirclesCause> {
    let found = alerts(script);
    assert!(found.len() < 2, "{found:?}");
    found.first().and_then(|a| a.details.cause)
}

#[test]
fn the_same_check_fails_three_times_in_a_row() {
    assert_eq!(cause(|j| fails(j, 2)), None);
    let found = alerts(|j| {
        for n in 0..7 {
            j.write("dev-1", &format!("src/{n}.rs"));
            fails(j, 1);
        }
    });
    let [alert] = found.as_slice() else {
        panic!("one alert, not also a repeated error: {found:?}");
    };
    assert_eq!(alert.rule, StallRule::GoesInCircles);
    assert_eq!(alert.agent.as_deref(), Some("dev-1"));
    let details = &alert.details;
    assert_eq!(details.cause, Some(CirclesCause::SameCheck));
    assert_eq!(details.subject.as_deref(), Some("cargo test"));
    assert_eq!(
        (details.count, details.attempts.len()),
        (Some(7), MAX_ATTEMPTS)
    );
    assert_eq!(details.attempts[4].files, ["src/6.rs"]);
    assert!(details.attempts[4].text.contains("mismatched types"));
    assert_eq!(alert.since, state_first_failure());
}

/// Four events before the first failure of the test above, its call and its result.
fn state_first_failure() -> Timestamp {
    Timestamp::from_second(1_800_000_000 + 4 + 2 + 2).unwrap()
}

#[test]
fn a_success_or_another_check_breaks_the_row() {
    let broken = |j: &mut Agents| {
        fails(j, 2);
        j.shell("dev-1", "cargo test", OK, false);
        fails(j, 2);
    };
    assert_eq!(cause(broken), None);
    let ended = |j: &mut Agents| {
        fails(j, 3);
        j.shell("dev-1", "cargo test", OK, false);
    };
    assert!(alerts(ended).is_empty(), "nor a repeated error");
    // Each fails, none of them again and again.
    let several = |j: &mut Agents| {
        for name in ["a", "b", "c"] {
            let output = format!("Exit code 101\nerror in {name}\ntest result: FAILED. 1 failed");
            j.shell("dev-1", &format!("cargo test {name}"), &output, true);
        }
    };
    assert_eq!(cause(several), None);
}

#[test]
fn an_unknown_result_is_no_failure() {
    let hidden = |j: &mut Agents| {
        for _ in 0..4 {
            j.shell("dev-1", "cargo test || true", "something", false);
            j.shell("dev-1", "cargo test; echo done", "done", false);
        }
    };
    assert_eq!(cause(hidden), None);
}

#[test]
fn the_same_file_is_written_again_between_failures() {
    let writes = |j: &mut Agents, checks: &[&str]| {
        for n in 0..5 {
            j.write("dev-1", "src/a.rs");
            if let Some(check) = checks.get(n) {
                let output = format!("Exit code 101\n{check}\ntest result: FAILED. 1 failed");
                j.shell("dev-1", check, &output, true);
            }
        }
    };
    assert_eq!(cause(|j| writes(j, &[])), None, "a big change, no failure");
    assert_eq!(cause(|j| writes(j, &["cargo test a"])), None);
    let found = alerts(|j| writes(j, &["cargo test a", "cargo test b"]));
    let details = &found[0].details;
    assert_eq!(details.cause, Some(CirclesCause::SameFile));
    assert_eq!(details.subject.as_deref(), Some("src/a.rs"));
    assert_eq!((details.count, details.attempts.len()), (Some(5), 2));
    let passes = |j: &mut Agents| {
        writes(j, &["cargo test a", "cargo test b"]);
        j.shell("dev-1", "cargo test", OK, false);
    };
    assert_eq!(cause(passes), None);
}

#[test]
fn two_compactions_without_a_result() {
    let compacted = |between: fn(&mut Agents)| {
        cause(move |j| {
            j.agent("dev-2", Some("dev-1"));
            j.compacted("dev-1");
            between(j);
            j.compacted("dev-1");
        })
    };
    assert_eq!(compacted(|_| {}), Some(CirclesCause::Compactions));
    let looks = |j: &mut Agents| j.shell("dev-1", "ls", "a.rs", false);
    assert_eq!(compacted(looks), Some(CirclesCause::Compactions));
    assert_eq!(compacted(|j| j.write("dev-1", "a.rs")), None);
    // What an agent it created got done is its work too.
    assert_eq!(compacted(|j| j.write("dev-2", "a.rs")), None);
    assert_eq!(
        compacted(|j| j.shell("dev-1", "cargo test", OK, false)),
        None
    );
    let details = &alerts(|j| {
        j.compacted("dev-1");
        j.compacted("dev-1");
    })[0]
        .details;
    assert_eq!((details.count, details.attempts.len()), (Some(2), 2));
    assert_eq!(details.subject, None);
}

#[test]
fn only_an_agent_at_work_goes_in_circles() {
    let ended = |j: &mut Agents| {
        fails(j, 3);
        j.status("dev-1", AgentRunStatus::Succeeded);
    };
    assert_eq!(cause(ended), None);
    let paused = |j: &mut Agents| {
        fails(j, 3);
        j.events.push(ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Interrupted,
            reason: None,
        });
    };
    assert_eq!(cause(paused), None);
}

#[test]
fn the_switch_turns_the_three_causes_off() {
    let state = state(|j| {
        fails(j, 3);
        j.compacted("dev-1");
        j.compacted("dev-1");
    });
    let thresholds = StallThresholds {
        goes_in_circles: false,
        ..StallThresholds::default()
    };
    let now = Timestamp::from_second(1_800_000_100).unwrap();
    let found = stall_alerts(&"e1".into(), &state, now, &thresholds);
    // The errors are told as before.
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rule, StallRule::RepeatedError);
}

#[test]
fn a_dismissed_alert_comes_back_after_three_new_failures() {
    let with = |failures: usize| state(|j| fails(j, failures));
    let thresholds = StallThresholds::default();
    let journaled =
        |state: &ExecutionState, id: &str| dismissal(&"e1".into(), state, &thresholds, id).unwrap();
    let mut dismissed = BTreeSet::new();
    let first = alerts_of(&with(4), &dismissed)[0].id.clone();
    dismissed.insert(journaled(&with(4), &first));
    assert_eq!(alerts_of(&with(4), &dismissed), []);
    assert_eq!(alerts_of(&with(6), &dismissed), []);
    let second = alerts_of(&with(7), &dismissed)[0].id.clone();
    assert_eq!(second, format!("{first}.2"));
    assert_eq!(alerts_of(&with(8), &dismissed)[0].id, second);
    dismissed.insert(journaled(&with(8), &second));
    assert_eq!(alerts_of(&with(10), &dismissed), []);
    assert_eq!(alerts_of(&with(11), &dismissed)[0].id, format!("{first}.3"));
    // It starts again after a success: another situation.
    let again = state(|j| {
        fails(j, 4);
        j.shell("dev-1", "cargo test", OK, false);
        fails(j, 3);
    });
    let id = &alerts_of(&again, &dismissed)[0].id;
    assert!(!id.starts_with(&first), "{id}");
}

#[test]
fn the_alert_says_its_cause_in_json() {
    let found = alerts(|j| fails(j, 3));
    let json = serde_json::to_value(&found[0]).unwrap();
    assert_eq!(json["rule"], "goes_in_circles");
    assert_eq!(json["details"]["cause"], "same_check");
    assert_eq!(json["details"]["count"], json!(3));
}
