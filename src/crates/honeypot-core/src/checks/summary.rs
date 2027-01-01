//! What the test runners say at the end of their work, and the first line that tells a failure.

use super::Runner;

/// What the lines of a runner say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Reading {
    pub passed: bool,
    pub failed: bool,
    /// It says that no test ran.
    pub empty: bool,
    pub count: Option<u32>,
    pub failures: Option<u32>,
    /// The runner writes one summary per program: the count is right only when they all show.
    pub adds_up: bool,
}

impl Reading {
    fn seen(&self) -> bool {
        self.passed || self.failed || self.empty
    }
}

/// The colours of a terminal say nothing here.
pub(super) fn without_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

pub(super) fn read(text: &str, runner: Runner) -> Reading {
    const ALL: &[fn(&str) -> Reading] = &[cargo, nextest, jest, vitest, pytest, go, dotnet, others];
    match runner {
        Runner::Cargo => cargo(text),
        Runner::Nextest => nextest(text),
        Runner::Jest => jest(text),
        Runner::Vitest => vitest(text),
        Runner::Pytest => pytest(text),
        Runner::Go => go(text),
        Runner::Dotnet => dotnet(text),
        Runner::Any => {
            let seen: Vec<Reading> = ALL
                .iter()
                .map(|read| read(text))
                .filter(Reading::seen)
                .collect();
            let failed = seen.iter().any(|r| r.failed) || a_script_failed(text);
            let mut out = Reading {
                failed,
                passed: !failed && seen.iter().any(|r| r.passed),
                empty: !failed && !seen.is_empty() && seen.iter().all(|r| r.empty),
                ..Reading::default()
            };
            if let [only] = seen.as_slice() {
                (out.count, out.failures) = (only.count, only.failures);
                out.adds_up = only.adds_up;
            }
            out
        }
    }
}

/// The one runner whose summary is in the output; `None` when there are several, or none.
pub(super) fn only_runner(text: &str) -> Option<Runner> {
    const KNOWN: [Runner; 6] = [
        Runner::Cargo,
        Runner::Nextest,
        Runner::Jest,
        Runner::Vitest,
        Runner::Pytest,
        Runner::Go,
    ];
    let mut seen = KNOWN.into_iter().filter(|r| read(text, *r).seen());
    seen.next().filter(|_| seen.next().is_none())
}

fn a_script_failed(text: &str) -> bool {
    text.lines().map(str::trim_start).any(|line| {
        line.starts_with("npm ERR!")
            || line.starts_with("npm error")
            || line.starts_with("ELIFECYCLE")
            || line.starts_with("error Command failed")
    })
}

/// The number written before `word`: `3 passed`.
fn before(line: &str, word: &str) -> Option<u32> {
    let words: Vec<&str> = line
        .split(|c: char| c.is_whitespace() || ",;|()[]=".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    words
        .windows(2)
        .find(|pair| pair[1] == word)
        .and_then(|pair| pair[0].parse().ok())
}

/// The number written after `label`: `Failed:     3`.
fn after(line: &str, label: &str) -> Option<u32> {
    let rest = line.split_once(label)?.1.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Adds up the summaries of a runner.
#[derive(Default)]
struct Sum {
    lines: u32,
    passed: u32,
    failed: u32,
    /// Something else than a test failed.
    broken: bool,
}

impl Sum {
    fn add(&mut self, passed: Option<u32>, failed: Option<u32>) {
        self.lines += 1;
        self.passed += passed.unwrap_or_default();
        self.failed += failed.unwrap_or_default();
    }

    fn reading(&self, adds_up: bool) -> Reading {
        let failed = self.failed > 0 || self.broken;
        let ran = self.passed + self.failed;
        Reading {
            failed,
            passed: !failed && self.lines > 0 && ran > 0,
            empty: !failed && self.lines > 0 && ran == 0,
            count: (ran > 0).then_some(ran),
            failures: (self.failed > 0).then_some(self.failed),
            adds_up,
        }
    }
}

fn cargo(text: &str) -> Reading {
    let mut sum = Sum::default();
    for line in text.lines().map(str::trim_start) {
        if let Some(rest) = line.strip_prefix("test result: ") {
            sum.add(before(rest, "passed"), before(rest, "failed"));
            sum.broken |= rest.starts_with("FAILED");
        }
        sum.broken |= line.starts_with("error: test failed")
            || line.starts_with("error: could not compile")
            || line.starts_with("error[E")
            || line.starts_with("error: ") && line.contains(" failed:");
    }
    sum.reading(true)
}

fn nextest(text: &str) -> Reading {
    let mut sum = Sum::default();
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("Summary [") && line.contains(" run: ") {
            sum.add(before(line, "passed"), before(line, "failed"));
            sum.broken |= line.contains("timed out") || line.contains("exec failed");
        }
        sum.broken |=
            line.starts_with("error: test run failed") || line.starts_with("error: could not");
    }
    sum.reading(false)
}

fn jest(text: &str) -> Reading {
    let mut sum = Sum::default();
    let mut suites = false;
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("Test Suites:") && line.contains(" total") {
            suites = true;
            sum.broken |= before(line, "failed").is_some_and(|n| n > 0);
        } else if line.starts_with("Tests:") && line.contains(" total") {
            let line = line.trim_start_matches("Tests:");
            sum.add(before(line, "passed"), before(line, "failed"));
        }
    }
    with_files(sum.reading(false), suites)
}

fn vitest(text: &str) -> Reading {
    let mut sum = Sum::default();
    let mut files = false;
    for line in text.lines().map(str::trim) {
        let counted = |rest: &str| {
            rest.starts_with(char::is_whitespace)
                && rest.trim_start().starts_with(|c: char| c.is_ascii_digit())
        };
        if let Some(rest) = line.strip_prefix("Test Files").filter(|r| counted(r)) {
            files = true;
            sum.broken |= before(rest, "failed").is_some_and(|n| n > 0);
        } else if let Some(rest) = line.strip_prefix("Tests").filter(|r| counted(r)) {
            sum.add(before(rest, "passed"), before(rest, "failed"));
        } else if let Some(rest) = line.strip_prefix("Errors").filter(|r| counted(r)) {
            sum.broken |= rest.contains("error");
        }
    }
    with_files(sum.reading(false), files)
}

/// A file of tests that does not start has no failed test: without its line, a success is not
/// sure.
fn with_files(reading: Reading, seen: bool) -> Reading {
    Reading {
        passed: reading.passed && seen,
        ..reading
    }
}

fn pytest(text: &str) -> Reading {
    let mut sum = Sum::default();
    for line in text.lines() {
        let line = line.trim_matches(|c: char| c == '=' || c.is_whitespace());
        let timed = line.rsplit_once(" in ").is_some_and(|(_, time)| {
            let time = time.split_whitespace().next().unwrap_or_default();
            time.strip_suffix('s')
                .is_some_and(|n| n.parse::<f64>().is_ok())
        });
        if !timed {
            continue;
        }
        let errors = before(line, "error").or_else(|| before(line, "errors"));
        let (passed, failed) = (before(line, "passed"), before(line, "failed"));
        if errors.or(passed).or(failed).is_some() || line.starts_with("no tests ran") {
            sum.add(passed, failed);
            sum.broken |= errors.is_some();
        }
    }
    sum.reading(false)
}

/// Its packages say `ok` or `FAIL`, never how many tests they have.
fn go(text: &str) -> Reading {
    let (mut passed, mut failed, mut empty) = (false, false, false);
    for line in text.lines() {
        failed |= line == "FAIL"
            || line.starts_with("FAIL\t")
            || line.starts_with("FAIL ")
            || line.starts_with("--- FAIL");
        let none = line.contains("[no test files]") || line.contains("[no tests to run]");
        empty |= none;
        passed |= !none && (line.starts_with("ok  ") || line.starts_with("ok \t"));
    }
    Reading {
        failed,
        passed: passed && !failed,
        empty: empty && !passed && !failed,
        adds_up: true,
        ..Reading::default()
    }
}

fn dotnet(text: &str) -> Reading {
    let mut sum = Sum::default();
    let mut lines = text.lines().map(str::trim_start);
    while let Some(line) = lines.next() {
        if line.starts_with("Passed!  - ") || line.starts_with("Failed!  - ") {
            sum.add(after(line, "Passed:"), after(line, "Failed:"));
            sum.broken |= line.starts_with("Failed!");
        } else if let Some(rest) = line.strip_prefix("Test run summary: ") {
            let (mut passed, mut failed) = (None, None);
            for line in lines.by_ref().take(5) {
                passed = passed.or_else(|| after(line, "succeeded: "));
                failed = failed.or_else(|| after(line, "failed: "));
            }
            sum.add(passed, failed);
            sum.broken |= rest.starts_with("Failed!");
        }
        sum.broken |= line.contains(": error ") || line.starts_with("Build FAILED");
    }
    sum.reading(true)
}

/// Mocha, the runner of Node, Playwright.
fn others(text: &str) -> Reading {
    let mut sum = Sum::default();
    let mut failed = None;
    for line in text.lines().map(str::trim) {
        let marked = line.strip_prefix("# ").or_else(|| line.strip_prefix("ℹ "));
        if let Some(passed) = marked.and_then(|l| l.strip_prefix("pass ")) {
            sum.add(passed.trim().parse().ok(), None);
        } else if let Some(n) = marked.and_then(|l| l.strip_prefix("fail ")) {
            failed = n.trim().parse::<u32>().ok();
        } else if let Some((number, rest)) = line.split_once(' ')
            && let Ok(number) = number.parse::<u32>()
        {
            match rest.split_once(" (").map_or(rest, |(word, _)| word) {
                "passing" => sum.add(Some(number), None),
                "passed" if rest.ends_with(')') => sum.add(Some(number), None),
                "failing" | "failed" => failed = Some(number),
                _ => {}
            }
        }
    }
    sum.failed = failed.unwrap_or_default();
    sum.reading(false)
}

/// Lines a runner writes when tests fail, one per way to fail: a search that keeps them would
/// have shown a failure. None: not known.
pub(super) fn failing_lines(runner: Runner) -> &'static [&'static str] {
    match runner {
        Runner::Cargo => &[
            "test result: FAILED. 1 passed; 1 failed; 0 ignored",
            "error: test failed, to rerun pass",
            "error: could not compile",
        ],
        Runner::Nextest => &[
            "Summary [ 0.1s] 2 tests run: 1 passed, 1 failed, 0 skipped",
            "error: test run failed",
        ],
        Runner::Jest => &[
            "Tests: 1 failed, 1 passed, 2 total",
            "Test Suites: 1 failed, 1 passed, 2 total",
        ],
        Runner::Vitest => &[
            "Tests 1 failed | 1 passed (2)",
            "Test Files 1 failed | 1 passed (2)",
        ],
        Runner::Pytest => &["1 failed, 1 passed in 0.1s", "1 error in 0.1s"],
        Runner::Go => &["FAIL\tpackage"],
        Runner::Dotnet | Runner::Any => &[],
    }
}

/// The first line that says what failed, else the first one with something to say.
pub(super) fn failure_line(text: &str) -> Option<String> {
    const NOISE: &[&str] = &[
        "Compiling ",
        "Finished ",
        "Running ",
        "Checking ",
        "Blocking ",
        "Downloading ",
        "Exit code ",
        "> ",
        "running ",
        "warning",
    ];
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty());
    let tells = |line: &&str| {
        let lower = line.to_ascii_lowercase();
        line.contains("FAILED")
            || line.starts_with("FAIL")
            || line.starts_with("--- FAIL")
            || line.starts_with(['✗', '×', '✕', '●'])
            || line.contains("panicked at")
            || lower.starts_with("error")
            || lower.contains("error:")
            || lower.contains(": error ")
            || lower.starts_with("assert")
    };
    lines()
        .filter(|line| !line.starts_with("test result:"))
        .find(tells)
        .or_else(|| lines().find(|line| !NOISE.iter().any(|noise| line.starts_with(noise))))
        .map(str::to_owned)
}
