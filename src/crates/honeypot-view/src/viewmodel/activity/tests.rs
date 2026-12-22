use super::*;
use crate::viewmodel::tests::{calm_step, fact_entry};
use crate::viewmodel::*;

#[test]
fn test_counts_read_cargo_pytest_and_jest() {
    assert_eq!(
        test_counts("test result: ok. 11 passed; 0 failed; 0 ignored"),
        Some((11, 0))
    );
    // Two cargo test binaries add up.
    assert_eq!(
        test_counts("test result: ok. 3 passed; 0 failed\ntest result: FAILED. 4 passed; 2 failed"),
        Some((7, 2))
    );
    assert_eq!(
        test_counts("===== 11 passed, 1 failed in 0.42s ====="),
        Some((11, 1))
    );
    assert_eq!(
        test_counts("Tests:       1 failed, 11 passed, 12 total"),
        Some((11, 1))
    );
    assert_eq!(test_counts("Compiling honeypot v0.1.0"), None);
    assert_eq!(test_counts("the build passed review"), None);
}

#[test]
fn activity_groups_facts_by_step_newest_step_first() {
    let steps = [
        calm_step("spec", StepState::Succeeded),
        calm_step("build", StepState::Running),
    ];
    let entries = vec![
        fact_entry("spec", "a", LogKind::Read, LogFact::None),
        fact_entry("spec", "", LogKind::Event, LogFact::StepSucceeded),
        fact_entry(
            "build",
            "dev",
            LogKind::Write,
            LogFact::Wrote("x.rs".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Write,
            LogFact::Wrote("x.rs".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Write,
            LogFact::Wrote("y.rs".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Command,
            LogFact::Ran("cargo test".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Command,
            LogFact::Tests {
                passed: 3,
                failed: 1,
            },
        ),
        fact_entry("build", "dev", LogKind::Command, LogFact::Error),
    ];
    let summary = activity_summary(&entries, &steps);
    let names: Vec<&str> = summary.iter().map(|s| s.step.as_str()).collect();
    assert_eq!(names, ["build", "spec"]);
    assert_eq!(summary[0].state, Some(StepState::Running));
    assert_eq!(summary[1].facts, [ActivityFact::StepSucceeded]);
    let build = &summary[0].facts;
    // Problems first, then the work; files are counted once.
    assert_eq!(
        build[0],
        ActivityFact::Tests {
            passed: 3,
            failed: 1
        }
    );
    assert!(build[0].is_problem());
    assert!(build.contains(&ActivityFact::Errors { n: 1 }));
    assert!(build.contains(&ActivityFact::Wrote {
        agent: "dev".into(),
        files: 2
    }));
    assert!(build.contains(&ActivityFact::Ran {
        agent: "dev".into(),
        n: 1
    }));
}

#[test]
fn activity_keeps_at_most_ten_facts_per_step() {
    let steps = [calm_step("build", StepState::Running)];
    let entries: Vec<LogEntry> = (0..30)
        .map(|i| {
            fact_entry(
                "build",
                &format!("agent-{i}"),
                LogKind::Write,
                LogFact::Wrote("x.rs".into()),
            )
        })
        .collect();
    let summary = activity_summary(&entries, &steps);
    assert_eq!(summary[0].facts.len(), ACTIVITY_MAX_FACTS);
    // A step with only reads says nothing: it is left out.
    let reads = vec![fact_entry("build", "a", LogKind::Read, LogFact::None)];
    assert!(activity_summary(&reads, &steps).is_empty());
}

#[test]
fn activity_facts_read_in_english() {
    honeypot_i18n::set_locale("en");
    let wrote = ActivityFact::Wrote {
        agent: "dev-1".into(),
        files: 3,
    };
    assert_eq!(wrote.text(), "dev-1 changed 3 files");
    assert_eq!(
        ActivityFact::Tests {
            passed: 11,
            failed: 0
        }
        .text(),
        "Tests green: 11 passed"
    );
    assert_eq!(ActivityFact::Errors { n: 1 }.text(), "1 error");
}
