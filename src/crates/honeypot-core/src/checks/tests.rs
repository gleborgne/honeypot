use serde_json::json;

use super::*;

const DECLARED: &[(&str, &str)] = &[
    ("web", "cd web && npm run check:all"),
    ("lint", "cargo clippy --all-targets"),
    ("unit", "cargo test --workspace"),
];

const CARGO_OK: &str = "running 3 tests\ntest result: ok. 3 passed; 0 failed; 1 ignored; 0 measured\n\
     test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured\n";
const CARGO_FAILED: &str = "test a::works ... ok\ntest a::adds ... FAILED\n\
     test result: FAILED. 1 passed; 2 failed; 0 ignored\nerror: test failed, to rerun pass `--lib`\n";

fn seen(line: &str) -> Option<SeenCheck> {
    SeenCheck::of_command(line, Shell::Posix, &[])
}

fn name(line: &str) -> Option<String> {
    seen(line).map(|c| c.name)
}

/// `(passed, count, failed)` of a command which printed `output` and ended with `code`.
fn ended(line: &str, output: &str, code: i64) -> Option<(bool, Option<u32>, Option<u32>)> {
    let check = seen(line).unwrap_or_else(|| panic!("not a test: {line}"));
    let text = match code {
        0 => output.to_owned(),
        code => format!("Exit code {code}\n{output}"),
    };
    let outcome = check.ended(&json!(text), code != 0, true)?;
    Some((outcome.passed, outcome.count, outcome.failed))
}

#[test]
fn test_commands_are_known_however_they_are_written() {
    for (line, expected) in [
        ("cargo test", "cargo test"),
        ("cargo +nightly test -p core", "cargo test"),
        ("RUST_BACKTRACE=1 cargo t -q", "cargo test"),
        ("cd src && cargo test 2>&1", "cargo test"),
        ("env CI=1 timeout 60 pytest -x", "pytest"),
        ("cargo nextest run", "cargo nextest run"),
        ("npm test", "npm test"),
        ("npm --prefix web run test:unit", "npm run test:unit"),
        ("pnpm --filter app vitest run", "pnpm vitest"),
        ("yarn workspace app test", "yarn test"),
        ("pnpm jest --credentials test:PRIVATE", "pnpm jest"),
        ("npm test -- --credentials test:PRIVATE", "npm test"),
        ("pnpm --token test:PRIVATE run test", "pnpm test"),
        ("npx --yes jest src", "npx jest"),
        ("python -m pytest tests", "python -m pytest"),
        ("uv run pytest", "uv run pytest"),
        ("dotnet test App.sln", "dotnet test"),
        ("go test ./...", "go test"),
        ("go test -args -token=PRIVATE", "go test"),
        ("./node_modules/.bin/vitest run", "vitest"),
        ("bash -lc 'cd a && cargo test'", "cargo test"),
        (
            "cd \"$(git rev-parse --show-toplevel)\" && cargo test",
            "cargo test",
        ),
        ("cargo test -p a && cargo test -p b", "cargo test"),
        ("# all of them\ncargo test", "cargo test"),
    ] {
        assert_eq!(name(line).as_deref(), Some(expected), "{line}");
    }
}

#[test]
fn what_is_no_test_is_not_taken_for_one() {
    for line in [
        "cargo build",
        "cargo test --no-run",
        "cargo test -- --list",
        "cargo test --help",
        "grep -rn 'cargo test' docs",
        "echo cargo test",
        "git commit -m 'cargo test passes'",
        "npm run build",
        "npm run test:watch",
        "npx vitest list",
        "pytest --collect-only",
        "dotnet test --list-tests",
        "go test -c",
        "cat <<EOF\ncargo test\nEOF",
        "for p in a b; do (cargo test -p $p); done",
        "echo 'unclosed",
    ] {
        assert_eq!(name(line), None, "{line}");
    }
}

#[test]
fn powershell_is_read_its_way() {
    let seen = |line| SeenCheck::of_command(line, Shell::PowerShell, &[]).map(|c| (c.name, c.exit));
    let both = |name: &str| Some((name.to_owned(), Exit::Both));
    assert_eq!(
        seen("Set-Location C:\\work\\src; cargo test"),
        both("cargo test")
    );
    assert_eq!(
        seen("$env:CI = '1'; & \"C:\\Program Files\\dotnet\\dotnet.exe\" test"),
        both("dotnet test")
    );
    assert_eq!(seen("cargo test `\n  -p core"), both("cargo test"));
    assert_eq!(
        seen("cargo test 2>&1 | Select-Object -Last 20"),
        Some(("cargo test".to_owned(), Exit::Hidden))
    );
}

#[test]
fn the_exit_status_decides_when_it_is_the_one_of_the_tests() {
    assert_eq!(
        ended("cargo test", CARGO_OK, 0),
        Some((true, Some(7), None))
    );
    assert_eq!(
        ended("cd src && cargo test", CARGO_FAILED, 101),
        Some((false, Some(3), Some(2)))
    );
    // Without any summary, the status is enough.
    assert_eq!(ended("go test ./...", "", 0), Some((true, None, None)));
    assert_eq!(
        ended("cargo test", "error[E0425]: cannot find value", 101),
        Some((false, None, None))
    );
    assert_eq!(
        ended("set -o pipefail; cargo test | tail -5", "", 0),
        Some((true, None, None))
    );
}

#[test]
fn a_hidden_status_leaves_the_summary_or_nothing() {
    for line in [
        "cargo test || true",
        "cargo test; echo done",
        "cargo test 2>&1 | tee out.txt",
        "cargo build || cargo test",
    ] {
        assert_eq!(ended(line, "", 0), None, "{line}");
        assert_eq!(ended(line, "done", 0), None, "{line}");
        assert_eq!(
            ended(line, CARGO_OK, 0),
            Some((true, Some(7), None)),
            "{line}"
        );
        assert_eq!(
            ended(line, CARGO_FAILED, 0).map(|o| o.0),
            Some(false),
            "{line}"
        );
    }
    // The end of the output: the result, not how many tests there were.
    let end = "test result: ok. 4 passed; 0 failed; 0 ignored\n";
    assert_eq!(
        ended("cargo test 2>&1 | tail -3", end, 0),
        Some((true, None, None))
    );
}

#[test]
fn a_filter_that_would_hide_a_failure_proves_nothing() {
    let ok = "test result: ok. 4 passed; 0 failed; 0 ignored\n";
    for line in [
        "cargo test | grep 'test result: ok'",
        // A program that dies writes no result.
        "cargo test | grep 'test result'",
        "cargo test | head -20",
        "cargo test | grep -v FAILED",
        "cargo test | grep -c passed",
        "cargo test > out.txt; grep passed out.txt",
        "cargo test | awk '/result/'",
    ] {
        assert_eq!(ended(line, ok, 0), None, "{line}");
    }
    for line in [
        "cargo test 2>&1 | grep -E 'test result|error'",
        "cargo test 2>&1 | grep -iE \"RESULT|ERROR\" | tail -5",
    ] {
        assert_eq!(ended(line, ok, 0).map(|o| o.0), Some(true), "{line}");
    }
    // What failed is said, whatever the filter.
    let failed = "test result: FAILED. 1 passed; 2 failed; 0 ignored";
    assert_eq!(
        ended("cargo test | head -20", failed, 0).map(|o| o.0),
        Some(false)
    );
}

#[test]
fn another_command_that_fails_is_not_the_tests() {
    let line = "cargo test && cargo clippy";
    assert_eq!(ended(line, "error: unused", 101), None);
    assert_eq!(ended(line, CARGO_OK, 101), Some((true, Some(7), None)));
    assert_eq!(ended(line, CARGO_OK, 0), Some((true, Some(7), None)));
}

#[test]
fn tests_that_did_not_run_have_no_result() {
    for (line, output, code) in [
        (
            "cargo test nothing",
            "test result: ok. 0 passed; 0 failed; 9 filtered out",
            0,
        ),
        ("cargo test", "", 124),
        ("cargo test", "bash: cargo: command not found", 127),
        (
            "cd nowhere && cargo test",
            "bash: cd: nowhere: No such file",
            1,
        ),
        ("npm test", "npm error Missing script: \"test\"", 1),
        (
            "npx vitest run",
            "No test files found, exiting with code 1",
            1,
        ),
        ("pytest", "no tests ran in 0.01s", 5),
    ] {
        assert_eq!(ended(line, output, code), None, "{line}: {output}");
    }
    // Refused, or stopped: an error without a status.
    let check = seen("cargo test").unwrap();
    assert_eq!(check.ended(&json!("The user said no"), true, true), None);
}

#[test]
fn a_harness_that_hides_the_status_is_not_believed() {
    let check = seen("cargo test").unwrap();
    assert_eq!(check.ended(&json!("done"), false, false), None);
    let passed = |output| check.ended(&output, false, false).map(|o| o.passed);
    assert_eq!(passed(json!(CARGO_OK)), Some(true));
    assert_eq!(passed(json!({"output": "", "exitCode": 0})), Some(true));
    assert_eq!(passed(json!({"output": "", "exitCode": 101})), Some(false));
}

#[test]
fn an_output_that_was_cut_is_not_counted() {
    let cut = format!("{CARGO_OK}\n[…]");
    assert_eq!(ended("cargo test", &cut, 0), Some((true, None, None)));
    assert_eq!(ended("cargo test || true", &cut, 0), None);
}

#[test]
fn a_check_of_the_project_that_hides_its_failure_did_not_pass() {
    let check = SeenCheck::of_project("unit", &[("unit", "cargo test || true")]);
    let outcome = check.told(true, CARGO_FAILED);
    assert!(!outcome.passed);
    assert_eq!(outcome.failed, Some(2));
    assert!(check.told(true, CARGO_OK).passed);
}

#[test]
fn the_last_lines_of_a_check_are_not_counted() {
    let check = SeenCheck::of_project("unit", &[]);
    assert!(check.told(true, CARGO_OK).count.is_some());
    let cut = format!("[... 12 earlier lines omitted ...]\n{CARGO_OK}");
    let outcome = check.told(true, &cut);
    assert_eq!((outcome.passed, outcome.count), (true, None));
    // An answer of an older journal does not say that it was cut.
    let lines = ANSWER_LINES - CARGO_OK.lines().count();
    let cut = format!("{}{CARGO_OK}", "test a ... ok\n".repeat(lines));
    assert_eq!(check.told(true, &cut).count, None);
}

#[test]
fn two_commands_with_other_arguments_are_two_checks() {
    let (one, other) = (seen("go test ./a").unwrap(), seen("go test ./b").unwrap());
    assert_eq!(one.name, other.name);
    assert_ne!(one.key, other.key);
}

#[test]
fn every_runner_says_it_in_its_own_words() {
    let jest =
        "Test Suites: 1 failed, 2 passed, 3 total\nTests:       1 failed, 5 passed, 6 total\n";
    let suite = "Test Suites: 1 failed, 2 passed, 3 total\nTests:       5 passed, 5 total\n";
    let vitest =
        "\u{1b}[2m Test Files \u{1b}[22m 3 passed (3)\n      Tests  12 passed | 1 skipped (13)\n";
    for (line, output, expected) in [
        (
            "cargo nextest run || true",
            "     Summary [   0.12s] 10 tests run: 9 passed, 1 failed, 0 skipped",
            (false, Some(10), Some(1)),
        ),
        ("npx jest || true", jest, (false, Some(6), Some(1))),
        ("npx jest || true", suite, (false, Some(5), None)),
        ("npm test | tail -5", vitest, (true, Some(12), None)),
        (
            "pytest | tail -1",
            "===== 5 passed, 1 warning in 0.12s =====",
            (true, Some(5), None),
        ),
        (
            "pytest -q; true",
            "1 failed, 4 passed in 0.12s",
            (false, Some(5), Some(1)),
        ),
        (
            "go test ./... | tail",
            "ok  \tapp/a\t0.1s\nFAIL\tapp/b [build failed]\nFAIL",
            (false, None, None),
        ),
        (
            "go test ./... | tail",
            "ok  \tapp/a\t0.1s",
            (true, None, None),
        ),
        (
            "dotnet test || true",
            "Passed!  - Failed:     0, Passed:     5, Skipped:     1, Total:     6, Duration: 3 ms",
            (true, Some(5), None),
        ),
        (
            "npm test || true",
            "  12 passing (30ms)\n  2 failing",
            (false, Some(14), Some(2)),
        ),
        (
            "npm test || true",
            "# tests 3\n# pass 3\n# fail 0",
            (true, Some(3), None),
        ),
    ] {
        assert_eq!(ended(line, output, 0), Some(expected), "{line}: {output}");
    }
}

#[test]
fn the_checks_of_the_project_have_their_name() {
    let seen = |line| {
        SeenCheck::of_command(line, Shell::Posix, DECLARED).map(|c| (c.name, c.source, c.is_test))
    };
    let declared = |name: &str, test| Some((name.to_owned(), TestSource::Declared, test));
    assert_eq!(seen("cd web && npm run check:all"), declared("web", true));
    assert_eq!(seen("cargo clippy --all-targets"), declared("lint", false));
    assert_eq!(
        seen("cargo test --workspace | tail"),
        declared("unit", true)
    );
    assert_eq!(
        seen("cargo test"),
        Some(("cargo test".to_owned(), TestSource::Recognised, true))
    );
    // HoneyPot and the agent run the same check.
    let ran = SeenCheck::of_project("unit", DECLARED);
    let typed = SeenCheck::of_command("cargo test --workspace", Shell::Posix, DECLARED).unwrap();
    assert_eq!(ran.key, typed.key);
    assert!(!SeenCheck::of_project("lint", DECLARED).is_test);
    assert!(SeenCheck::of_project("test", &[]).is_test);
}

#[test]
fn a_failure_is_told_by_its_first_useful_line() {
    let failure = |output: &str| {
        let text = format!("Exit code 101\n{output}");
        let check = seen("cargo test").unwrap();
        check.ended(&json!(text), true, true).unwrap().failure
    };
    assert_eq!(
        failure(&format!("   Compiling a v0.1.0\n{CARGO_FAILED}")).as_deref(),
        Some("test a::adds ... FAILED")
    );
    assert_eq!(
        failure("   Compiling a v0.1.0\nsomething odd").as_deref(),
        Some("something odd")
    );
}

#[test]
fn the_checks_of_every_repository_are_read() {
    let config = json!({"project": {"repos": [
        {"name": "a", "checks": {"test": "npm test"}},
        {"name": "b"},
    ]}});
    assert_eq!(declared_checks(&config), [("test", "npm test")]);
    assert!(declared_checks(&json!(null)).is_empty());
}

#[test]
fn a_file_written_before_the_tests_does_not_hide_them() {
    let line =
        "cat > a.rs <<'EOF'\nfn a() { (b) `c` }\ncargo clippy\nEOF\ncd src && cargo test 2>&1";
    assert_eq!(name(line).as_deref(), Some("cargo test"));
    assert_eq!(ended(line, CARGO_OK, 0), Some((true, Some(7), None)));
    assert_eq!(ended(line, CARGO_FAILED, 101).map(|o| o.0), Some(false));
    // Another command stands before it: its status is not the one of the tests.
    assert_eq!(ended(line, "", 101), None);
    // What is written is no command.
    assert_eq!(
        name("cat > report.md <<'E'\n- `cargo test` passes\ncargo test\nE"),
        None
    );
    assert_eq!(
        name("python - <<-E\ncargo test\n\tE\nnpm test").as_deref(),
        Some("npm test")
    );
    assert_eq!(
        name("cat <<A <<B\ncargo test\nA\nnpm test\nB\ngo test").as_deref(),
        Some("go test")
    );
    assert_eq!(name("cat <<E\ncargo test"), None);
}

#[test]
fn a_group_of_commands_is_read_unless_its_output_goes_elsewhere() {
    let line = "(cd web && npm test); cargo fmt";
    assert_eq!(name(line).as_deref(), Some("npm test"));
    assert_eq!(
        name("(cargo test && echo ok) || echo no").as_deref(),
        Some("cargo test")
    );
    assert_eq!(ended("(cargo test) || true", "", 0), None);
    for hidden in [
        "(cargo test; npm test) | tail -5",
        "(cargo test) > log.txt",
        "(cargo test &)",
        "(cargo test",
    ] {
        assert_eq!(name(hidden), None, "{hidden}");
    }
}

#[test]
fn a_filter_on_the_start_of_the_lines_shows_the_failures_too() {
    let ok = "test result: ok. 4 passed; 0 failed; 0 ignored\n";
    let line = "cargo test 2>&1 | grep -E \"^test result|FAILED|panicked|^error\"";
    assert_eq!(ended(line, ok, 0), Some((true, Some(4), None)));
    let broken = "error: could not compile `core` (lib test) due to 1 previous error";
    assert_eq!(ended(line, broken, 0).map(|o| o.0), Some(false));
    // The same filter twice, for two groups of tests.
    let twice = format!("{line}; {line}");
    assert_eq!(ended(&twice, &ok.repeat(2), 0), Some((true, Some(8), None)));
    // The second one would hide a crash.
    let other = format!("{line}; cargo test -p b | grep '^test result'");
    assert_eq!(ended(&other, &ok.repeat(2), 0), None);

    // A script: what it printed says which runner it starts.
    let web = "npm test 2>&1 | grep -E \"Tests|Test Files|FAIL\"";
    let vitest = " Test Files  30 passed (30)\n      Tests  357 passed (357)\n";
    assert_eq!(ended(web, vitest, 0), Some((true, Some(357), None)));
    assert_eq!(ended("npm test | grep Tests", vitest, 0), None);
    assert_eq!(ended(web, "", 0), None);
}
