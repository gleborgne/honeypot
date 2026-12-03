//! The `run_checks` action (spec §7): the checks declared in `project.yaml`, run through the
//! per-repository check lock, reported in one artifact.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, StepState};
use honeypot_engine::WorkspaceMode;

fn orchestration(step_extra: &str) -> String {
    format!(
        "name: verify\nsteps:\n  - id: checks\n    type: action\n    action: run_checks\n    output: checks.txt\n{step_extra}"
    )
}

/// Rewrites `project.yaml` with `app` (and `lib` when given) declaring the given checks.
fn declare(f: &Fixture, app: &str, lib: Option<&str>) {
    let app_path = f.repo.display().to_string().replace('\\', "/");
    let mut yaml = format!("name: Demo\nrepos:\n  - name: app\n    path: '{app_path}'\n{app}");
    if let Some(lib) = lib {
        let lib_dir = f.tmp.path().join("lib");
        init_repo(&lib_dir);
        let lib_path = lib_dir.display().to_string().replace('\\', "/");
        yaml.push_str(&format!("  - name: lib\n    path: '{lib_path}'\n{lib}"));
    }
    std::fs::write(
        f.config_root
            .join("projects")
            .join(PROJECT)
            .join("project.yaml"),
        yaml,
    )
    .unwrap();
}

fn report(f: &Fixture, id: &ExecutionId) -> String {
    std::fs::read_to_string(f.artifacts_dir(id).join("checks.txt")).unwrap()
}

fn failure_reason(f: &Fixture, id: &ExecutionId) -> Option<String> {
    f.journal(id).iter().find_map(|e| match &e.event {
        ExecutionEvent::StepStateChanged {
            state: StepState::Failed,
            reason,
            ..
        } => reason.clone(),
        _ => None,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn runs_every_check_in_name_order() {
    let f = Fixture::new(&[], &[("verify", &orchestration(""))], None);
    declare(
        &f,
        "    checks:\n      b_test: echo second-output\n      a_build: echo first-output\n",
        None,
    );
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let text = report(&f, &id);
    let a = text.find("check: a_build").expect(&text);
    let b = text.find("check: b_test").expect(&text);
    assert!(a < b, "{text}");
    assert!(text.contains("repo: app"), "{text}");
    assert!(text.contains("command: echo first-output"), "{text}");
    assert!(text.contains("exit code: 0"), "{text}");
    assert!(text.contains("second-output"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_check_does_not_stop_the_others_but_fails_the_step() {
    let f = Fixture::new(&[], &[("verify", &orchestration(""))], None);
    declare(
        &f,
        "    checks:\n      a_ok: echo fine\n      b_bad: echo boom && exit 3\n      c_ok: echo still-ran\n",
        None,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, step) = next_human(&mut rx, &id).await;
    assert_eq!(step, "checks");
    let text = report(&f, &id);
    assert!(text.contains("still-ran"), "{text}");
    assert!(text.contains("exit code: 3"), "{text}");
    assert!(text.contains("boom"), "{text}");
    f.engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let reason = failure_reason(&f, &id).expect("the step failed");
    assert!(reason.contains("app/b_bad"), "{reason}");
    assert!(!reason.contains("a_ok"), "{reason}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_declared_check_succeeds_with_a_note() {
    let f = Fixture::new(&[], &[("verify", &orchestration(""))], None);
    declare(&f, "", None);
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert!(report(&f, &id).contains("No checks declared"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repo_filter_runs_only_that_repository() {
    let f = Fixture::new(&[], &[("verify", &orchestration("    repo: lib\n"))], None);
    declare(
        &f,
        "    checks:\n      t: echo app-check\n",
        Some("    checks:\n      t: echo lib-check\n"),
    );
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let text = report(&f, &id);
    assert!(text.contains("repo: lib"), "{text}");
    assert!(!text.contains("repo: app"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_repo_every_repository_is_checked() {
    let f = Fixture::new(&[], &[("verify", &orchestration(""))], None);
    declare(
        &f,
        "    checks:\n      t: echo app-check\n",
        Some("    checks:\n      t: echo lib-check\n"),
    );
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let text = report(&f, &id);
    assert!(text.contains("repo: app"), "{text}");
    assert!(text.contains("repo: lib"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn checks_filter_runs_only_the_named_checks() {
    let f = Fixture::new(
        &[],
        &[("verify", &orchestration("    checks: [lint]\n"))],
        None,
    );
    declare(
        &f,
        "    checks:\n      build: echo build-ran\n      lint: echo lint-ran\n",
        None,
    );
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let text = report(&f, &id);
    assert!(text.contains("lint-ran"), "{text}");
    assert!(!text.contains("build-ran"), "{text}");
}

#[test]
fn an_unknown_check_name_is_a_validation_error_in_a_project() {
    let f = Fixture::new(&[], &[], None);
    declare(&f, "    checks:\n      build: echo ok\n", None);
    let dir = f
        .config_root
        .join("projects")
        .join(PROJECT)
        .join("orchestrations");
    std::fs::create_dir_all(&dir).unwrap();
    let step = "    checks: [build, nope]\n";
    std::fs::write(dir.join("verify.yaml"), orchestration(step)).unwrap();
    let mut catalog = honeypot_config::load_root(&f.config_root);
    honeypot_config::validate::validate(&mut catalog);
    let problems: Vec<_> = catalog
        .diagnostics
        .iter()
        .filter(|d| d.key == "config.diag.unknown_check")
        .collect();
    assert_eq!(problems.len(), 1, "{:?}", catalog.diagnostics);
}

#[test]
fn command_on_run_checks_is_a_validation_error() {
    let f = Fixture::new(
        &[],
        &[("verify", &orchestration("    command: cargo test\n"))],
        None,
    );
    let mut catalog = honeypot_config::load_root(&f.config_root);
    honeypot_config::validate::validate(&mut catalog);
    assert!(
        catalog
            .diagnostics
            .iter()
            .any(|d| d.key == "config.diag.run_checks_with_command")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unresolvable_check_name_fails_the_step() {
    let f = Fixture::new(
        &[],
        &[("verify", &orchestration("    checks: [nope]\n"))],
        None,
    );
    declare(&f, "    checks:\n      build: echo ok\n", None);
    let mut rx = f.engine.subscribe();
    let handle = f.start("verify", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, step) = next_human(&mut rx, &id).await;
    assert_eq!(step, "checks");
    f.engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    finish(handle).await;
    let reason = failure_reason(&f, &id).expect("the step failed");
    assert!(reason.contains("nope"), "{reason}");
}
