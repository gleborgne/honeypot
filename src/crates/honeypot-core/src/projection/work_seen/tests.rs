use serde_json::json;

use super::*;
use crate::projection::Projection;
use crate::projection::TestSource;
use crate::projection::test_util::{Agents, agent_journal};
use crate::{AgentRunStatus, PlanStep};

const OK: &str = "test result: ok. 12 passed; 0 failed; 0 ignored";
const KO: &str = "Exit code 101\nerror[E0308]: mismatched types\ntest result: FAILED. 3 passed; 2 failed; 0 ignored";

fn state(script: impl FnOnce(&mut Agents)) -> ExecutionState {
    ExecutionState::replay(&agent_journal(script))
}

fn work(script: impl FnOnce(&mut Agents)) -> WorkSeen {
    state(script).work
}

fn steps(list: &[(&str, PlanStatus)]) -> Progress {
    let steps = list.iter().map(|(title, status)| PlanStep {
        result: None,
        title: (*title).into(),
        status: *status,
    });
    Progress::of_steps(steps.collect()).unwrap()
}

#[test]
fn a_test_is_kept_with_its_result_and_an_unknown_one_is_not() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        j.shell("dev-1", "cargo test", OK, false);
        j.shell("dev-1", "cargo test", KO, true);
        j.shell("dev-1", "cargo clippy", "Exit code 101\nerror: x", true);
        j.shell("dev-1", "npm test | tail -5", "ok, I think", false);
        j.shell("dev-1", "ls", "a.rs", false);
    });
    let tests: Vec<_> = seen
        .tests
        .iter()
        .map(|t| (t.passed, t.count, t.failed))
        .collect();
    assert_eq!(tests, [(true, Some(12), None), (false, Some(5), Some(2))]);
    assert_eq!(seen.tests[0].name.as_deref(), Some("cargo test"));
    assert_eq!(seen.tests[0].source, TestSource::Recognised);
}

#[test]
fn a_failure_is_forgotten_once_the_same_tests_ended_nobody_knows_how() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        j.shell("dev-1", "cargo test", OK, false);
        j.shell("dev-1", "cargo test", KO, true);
        j.shell("dev-1", "cargo test | tail -5", "ok, I think", false);
    });
    // Not the old success either.
    assert_eq!(seen.tests, []);
    assert_eq!(seen.agents["dev-1"].tests, None);
}

#[test]
fn a_command_left_in_the_background_or_cut_with_its_turn_says_nothing() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        let input = json!({ "command": "cargo test", "run_in_background": true });
        j.call("dev-1", "b1", "Bash", input);
        j.result(
            "dev-1",
            "b1",
            json!("Command running in background with ID: x"),
            false,
        );
        // It lasted: Claude moved it there.
        let moved = "Command running in background with ID: y. Output is being written to: z";
        j.shell("dev-1", "cargo test", moved, false);
        j.call("dev-1", "b2", "Bash", json!({ "command": "cargo test" }));
        j.turn_over("dev-1");
        j.result("dev-1", "b2", json!(OK), false);
    });
    assert_eq!(seen.tests, []);
}

#[test]
fn a_check_of_the_project_counts_when_honeypot_runs_it_too() {
    let run = |passed: bool, output: &str| {
        json!([{ "type": "text", "text": json!({
            "passed": passed, "exit_code": i32::from(!passed), "output": output,
        }).to_string() }])
    };
    let seen = work(|j| {
        j.declare(json!({ "unit": "npm run checks", "lint": "npm run lint" }));
        j.agent("dev-1", None);
        let tool = "mcp__honeypot__run_check";
        j.call("dev-1", "c1", tool, json!({ "check": "unit" }));
        j.result(
            "dev-1",
            "c1",
            run(false, "Tests:       1 failed, 4 passed, 5 total"),
            false,
        );
        j.call("dev-1", "c2", tool, json!({ "check": "lint" }));
        j.result("dev-1", "c2", run(true, ""), false);
        // It could not run.
        j.call("dev-1", "c3", tool, json!({ "check": "unit" }));
        j.result("dev-1", "c3", json!("no such repository"), true);
        j.shell("dev-1", "npm run checks", "ok", false);
    });
    let tests: Vec<_> = seen
        .tests
        .iter()
        .map(|t| (t.name.as_deref().unwrap(), t.passed, t.source))
        .collect();
    assert_eq!(
        tests,
        [
            ("unit", false, TestSource::Declared),
            ("unit", true, TestSource::Declared)
        ]
    );
    // The same check, whoever runs it.
    assert_eq!(seen.agents["dev-1"].failing, []);
}

#[test]
fn a_harness_that_hides_failures_proves_nothing_by_its_silence() {
    let seen = |harness| {
        work(move |j| {
            j.agent("dev-1", None);
            j.session("dev-1", harness);
            j.shell("dev-1", "npm test", "done", false);
        })
        .tests
        .len()
    };
    assert_eq!(seen(HarnessKind::Claude), 1);
    assert_eq!(seen(HarnessKind::Acp), 0);
    assert_eq!(seen(HarnessKind::Opencode), 0);
}

#[test]
fn only_confirmed_writes_are_kept_once_each() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        j.agent("dev-2", Some("dev-1"));
        j.write("dev-1", r"C:\w\A.rs");
        j.write("dev-2", "C:/w/a.rs");
        j.write("dev-2", "src/b.rs");
        j.call("dev-1", "w1", "Edit", json!({ "file_path": "src/c.rs" }));
        j.result("dev-1", "w1", json!("no such text"), true);
        j.call("dev-1", "w2", "Edit", json!({ "file_path": "src/d.rs" }));
    });
    let files: Vec<_> = seen.written.values().map(|w| (&*w.path, &*w.by)).collect();
    assert_eq!(files, [("C:/w/a.rs", "dev-2"), ("src/b.rs", "dev-2")]);
}

#[test]
fn the_lists_stay_bounded() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        for n in 0..MAX_WRITTEN + 20 {
            j.write("dev-1", &format!("src/{n}.rs"));
        }
        for n in 0..12 {
            j.shell("dev-1", &format!("cargo test t{n}"), KO, true);
        }
        for n in 0..70 {
            j.call(
                "dev-1",
                &format!("o{n}"),
                "Bash",
                json!({ "command": "cargo test" }),
            );
        }
    });
    assert_eq!(seen.written.len(), MAX_WRITTEN);
    assert!(!seen.written.values().any(|w| w.path == "src/0.rs"));
    assert_eq!((seen.tests.len(), seen.open.len()), (MAX_FACTS, MAX_OPEN));
    let agent = &seen.agents["dev-1"];
    assert_eq!(
        (agent.failing.len(), agent.failures.len()),
        (MAX_FAILING, MAX_ATTEMPTS)
    );
    assert_eq!(agent.rewritten.len(), MAX_REWRITTEN);
}

#[test]
fn a_try_names_what_was_changed_before_it() {
    let seen = work(|j| {
        j.agent("chief", None);
        j.agent("dev-1", Some("chief"));
        j.agent("other", None);
        j.write("dev-1", "a.rs");
        j.write("other", "b.rs");
        j.shell("chief", "cargo test", KO, true);
        j.write("chief", "c.rs");
        j.shell("chief", "cargo test", KO, true);
    });
    let failing = &seen.agents["chief"].failing[0];
    let tries: Vec<_> = failing.attempts.iter().map(|a| a.files.join(",")).collect();
    assert_eq!(
        (failing.count, tries),
        (2, vec!["a.rs".to_owned(), "c.rs".to_owned()])
    );
    assert!(failing.attempts[0].text.contains("mismatched types"));
}

#[test]
fn a_passing_check_forgets_what_it_covers() {
    let failing = |passing: &'static str| {
        let seen = work(move |j| {
            j.agent("dev-1", None);
            j.write("dev-1", "a.rs");
            j.shell("dev-1", "cargo test menu", KO, true);
            j.shell("dev-1", "cargo clippy", "Exit code 101\nerror: x", true);
            j.shell("dev-1", passing, OK, false);
        });
        let agent = &seen.agents["dev-1"];
        (agent.failing.len(), agent.rewritten.len())
    };
    // Only commands that test are known without a declaration.
    assert_eq!(failing("cargo test"), (0, 0));
    assert_eq!(failing("cargo test menu"), (0, 0));
    assert_eq!(failing("cargo test menubar"), (1, 0));
    assert_eq!(failing("cd other && cargo test"), (1, 0));
}

#[test]
fn an_agent_that_ended_tries_nothing_any_more() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        j.write("dev-1", "a.rs");
        j.shell("dev-1", "cargo test", KO, true);
        j.compacted("dev-1");
        j.status("dev-1", AgentRunStatus::Succeeded);
    });
    let agent = &seen.agents["dev-1"];
    assert_eq!((agent.failing.len(), agent.rewritten.len()), (0, 0));
    assert_eq!((agent.failures.len(), agent.compactions.len()), (0, 0));
    assert_eq!((seen.tests.len(), seen.written.len()), (1, 1));
}

#[test]
fn a_plan_counts_what_was_added_after_its_start() {
    use PlanStatus::{Completed, InProgress, Pending};
    let first = |versions: &[&[(&str, PlanStatus)]]| {
        let versions: Vec<Progress> = versions.iter().map(|v| steps(v)).collect();
        let seen = work(|j| {
            j.agent("dev-1", None);
            versions.iter().for_each(|v| j.progress("dev-1", v.clone()));
        });
        seen.agents["dev-1"].first_steps
    };
    let start: &[_] = &[("a", InProgress), ("b", Pending)];
    assert_eq!(first(&[&[("a", Pending)], start]), 2, "still being written");
    let grown: &[_] = &[("a", Completed), ("b", InProgress), ("c", Pending)];
    assert_eq!(
        first(&[start, &[("a", Completed), ("b", Pending)], grown]),
        2
    );
    let other: &[_] = &[("x", InProgress), ("y", Pending), ("z", Pending)];
    assert_eq!(first(&[start, grown, other]), 3, "another plan");
}

#[test]
fn the_steps_of_the_agents_in_charge_are_told_when_they_end() {
    use PlanStatus::{Completed, InProgress, Pending};
    let seen = work(|j| {
        j.agent("chief", None);
        j.agent("dev-1", Some("chief"));
        for agent in ["chief", "dev-1"] {
            let step = |s: &str| format!("{agent} {s}");
            let (a, b) = (step("a"), step("b"));
            j.progress(agent, steps(&[(&a, InProgress), (&b, Pending)]));
            j.progress(agent, steps(&[(&a, Completed), (&b, InProgress)]));
            j.progress(agent, steps(&[(&a, Completed), (&b, InProgress)]));
        }
        let told = |n, step: &str| Progress::reported(n, Some(step.into()), None, vec![], None);
        j.agent("solo", None);
        j.progress("solo", told(1, "read"));
        j.progress("solo", told(2, "write"));
    });
    let done: Vec<_> = seen.steps_done.iter().map(|s| &*s.text).collect();
    assert_eq!(done, ["chief a", "read"]);
}

#[test]
fn the_last_words_are_a_sentence_of_any_agent() {
    let seen = work(|j| {
        j.agent("dev-1", None);
        j.says("dev-1", "I read it. The menu is **fixed**.");
        j.says("dev-1", "```\nlet a = 1;\n```");
    });
    assert_eq!(seen.said.unwrap().text, "The menu is fixed.");
}

#[test]
fn a_command_says_what_it_is_for() {
    let state = state(|j| {
        j.agent("dev-1", None);
        let input = json!({ "command": "rg menu", "description": "Find the menu\nand more" });
        j.call("dev-1", "c1", "Bash", input);
        j.call(
            "dev-1",
            "c2",
            "Agent",
            json!({ "description": "Look around" }),
        );
    });
    let actions = &state.agents["dev-1"].pulse.actions;
    assert_eq!(actions[0].purpose.as_deref(), Some("Find the menu"));
    assert_eq!(actions[1].purpose, None);
}

#[test]
fn a_state_written_before_reads_as_empty() {
    let mut old = serde_json::to_value(ExecutionState::default()).unwrap();
    old.as_object_mut().unwrap().remove("work");
    let state: ExecutionState = serde_json::from_value(old).unwrap();
    assert_eq!(state.work, WorkSeen::default());
}
