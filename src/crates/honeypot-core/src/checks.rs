//! The checks an agent runs, read from its commands and what they print.
//!
//! Strict on purpose: nobody must read "the tests pass" because of a guess. The exit status
//! decides when it is the one of the check; when a pipe, `|| true` or another command hides it,
//! only the summary the test runner prints does, and only if it would have shown a failure.
//! Everything else is unknown.

mod commands;
mod label;
mod shell;
mod summary;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::projection::TestSource;
use crate::stall::error_text;

pub use shell::Shell;

/// Longest name of a check and longest line kept of a failure, in characters.
const LINE_CHARS: usize = 200;

/// Lines of the output of a check in the answers HoneyPot gives to the agents.
pub const ANSWER_LINES: usize = 20;

/// Exit statuses that say nothing about the tests: the command was stopped, or never started.
const NOT_RUN: &[i64] = &[124, 125, 126, 127, 130, 137, 143];

/// Antigravity reports an interrupted command with exit code 1, even when the
/// agent stopped it via manage_task. Any output after the header is partial.
pub(crate) fn command_interrupted(output: &Value) -> bool {
    output.get("exit_code") == Some(&Value::from(1))
        && output
            .get("output")
            .and_then(Value::as_str)
            .and_then(|text| text.lines().next())
            == Some("Command was terminated by signal or canceled.")
}

/// Whose words the output is written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Runner {
    Cargo,
    Nextest,
    Jest,
    Vitest,
    Pytest,
    Go,
    Dotnet,
    /// A script, or several of them: any may show.
    Any,
}

/// What the exit status of the command says about the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Exit {
    Hidden,
    /// 0 is a success; anything else may come from another command.
    Success,
    Both,
}

/// What is left of the output of the check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Printed {
    All,
    /// Its last lines.
    End,
    /// The lines with one of these words; `^word`: those that start with it.
    Lines {
        words: Vec<String>,
        any_case: bool,
    },
    Unknown,
}

/// A check whose result is awaited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenCheck {
    /// The name the project gives it, else its command without its arguments.
    pub name: String,
    /// Two runs of the same check have the same key.
    pub key: String,
    pub source: TestSource,
    /// It runs tests. The others only tell whether the agent moves on.
    pub is_test: bool,
    runner: Runner,
    exit: Exit,
    printed: Printed,
}

/// How a check ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckOutcome {
    pub passed: bool,
    pub count: Option<u32>,
    pub failed: Option<u32>,
    /// What failed: the first useful line.
    pub failure: Option<String>,
}

/// The checks of the project in the frozen configuration of a run: name and command.
pub fn declared_checks(resolved_config: &Value) -> Vec<(&str, &str)> {
    let repos = resolved_config["project"]["repos"].as_array();
    repos
        .into_iter()
        .flatten()
        .filter_map(|repo| repo["checks"].as_object())
        .flatten()
        .filter_map(|(name, command)| Some((name.as_str(), command.as_str()?)))
        .collect()
}

impl SeenCheck {
    /// The check a shell command runs, if HoneyPot knows it.
    pub fn of_command(line: &str, shell: Shell, declared: &[(&str, &str)]) -> Option<Self> {
        let mut check = commands::recognise(line, shell, declared)?;
        check.name = shortened(&check.name);
        check.key = shortened(&check.key);
        Some(check)
    }

    /// The check `name`, run by HoneyPot itself.
    pub fn of_project(name: &str, declared: &[(&str, &str)]) -> Self {
        let command = declared
            .iter()
            .find(|(declared, _)| *declared == name)
            .map_or("", |(_, command)| *command);
        Self {
            name: shortened(name),
            key: shortened(&commands::declared_key(name)),
            source: TestSource::Declared,
            is_test: commands::is_test(name, command),
            runner: Runner::Any,
            exit: Exit::Both,
            printed: Printed::All,
        }
    }

    /// How a check HoneyPot ran ended: its answer says it.
    pub fn told(&self, passed: bool, output: &str) -> CheckOutcome {
        let text = summary::without_colours(output);
        let read = summary::read(&text, self.runner);
        // `cargo test || true` ends well whatever its tests say.
        let passed = passed && !read.failed;
        // Before it said what it leaves out, an answer had the last lines and nothing more.
        let whole = !is_cut(&text) && text.lines().count() != ANSWER_LINES;
        self.outcome(passed, read, &text, whole)
    }

    /// How the command ended, or `None` when nothing says it for sure. `failed`: its harness
    /// calls the result an error; `trusted`: the harness does so whenever the command fails.
    pub fn ended(&self, output: &Value, failed: bool, trusted: bool) -> Option<CheckOutcome> {
        if command_interrupted(output) {
            return None;
        }
        let text = summary::without_colours(&error_text(output));
        // Claude moves a command that lasts to the background, and answers before it ends.
        if text
            .trim_start()
            .starts_with("Command running in background")
        {
            return None;
        }
        let code = match exit_code(output, &text) {
            None if !failed && trusted => Some(0),
            code => code,
        };
        if code.is_some_and(|code| code < 0 || NOT_RUN.contains(&code)) {
            return None;
        }
        let whole = !is_cut(&text);
        let read = summary::read(&text, self.runner);
        let by_status = match (code, self.exit) {
            (Some(0), Exit::Success | Exit::Both) => Some(true),
            (Some(_), Exit::Both) => Some(false),
            _ => None,
        };
        let passed = match by_status {
            // A script may end well whatever its tests say.
            Some(true) if self.runner == Runner::Any && read.failed => false,
            Some(true) if read.empty => return None,
            Some(true) => true,
            _ if read.count.is_none() && never_started(&text) => return None,
            _ if read.failed => false,
            // From 2 to 5, pytest was stopped, badly called or found no test.
            Some(false) if read.empty || (self.runner == Runner::Pytest && code != Some(1)) => {
                return None;
            }
            Some(false) => false,
            // Stopped in the middle, for a reason that is not known.
            None if failed && code.is_none() => return None,
            None if read.passed && whole && self.would_show_a_failure(&text) => true,
            None => return None,
        };
        let complete = whole && !matches!(self.printed, Printed::End | Printed::Unknown);
        Some(self.outcome(passed, read, &text, complete))
    }

    fn outcome(
        &self,
        passed: bool,
        read: summary::Reading,
        text: &str,
        complete: bool,
    ) -> CheckOutcome {
        let counted = complete || !read.adds_up;
        CheckOutcome {
            passed,
            count: read.count.filter(|_| counted),
            failed: read.failures.filter(|_| counted && !passed),
            failure: (!passed)
                .then(|| summary::failure_line(text))
                .flatten()
                .map(|line| shortened(&line)),
        }
    }

    fn would_show_a_failure(&self, text: &str) -> bool {
        match &self.printed {
            Printed::All => true,
            // It says nothing at the end about a project that failed before.
            Printed::End => self.runner != Runner::Dotnet,
            Printed::Lines { words, any_case } => {
                // A script does not say its runner; what it printed does.
                let lines = summary::failing_lines(match self.runner {
                    Runner::Any => summary::only_runner(text).unwrap_or(Runner::Any),
                    runner => runner,
                });
                let kept = |line: &str| {
                    words.iter().any(|word| {
                        let (line, word) = match any_case {
                            true => (line.to_lowercase(), word.to_lowercase()),
                            false => (line.to_owned(), word.clone()),
                        };
                        match word.strip_prefix('^') {
                            Some(word) => line.starts_with(word),
                            None => line.contains(&word),
                        }
                    })
                };
                !lines.is_empty() && lines.iter().all(|line| kept(line))
            }
            Printed::Unknown => false,
        }
    }
}

/// The status a result carries: in a field, or in the line its harness adds.
fn exit_code(output: &Value, text: &str) -> Option<i64> {
    let field = ["exit_code", "exitCode", "exit_status"]
        .iter()
        .find_map(|key| output.get(key)?.as_i64())
        .or_else(|| output.get("metadata")?.get("exit")?.as_i64());
    let number = |rest: &str| {
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '-')
            .unwrap_or(rest.len());
        rest[..end].parse().ok()
    };
    field
        .or_else(|| number(text.trim_start().strip_prefix("Exit code ")?))
        .or_else(|| {
            let last = text.trim_end().lines().next_back()?;
            number(last.trim().strip_prefix("Command exited with code ")?)
        })
}

/// A part of the output was left out, by HoneyPot or by the harness.
fn is_cut(text: &str) -> bool {
    text.ends_with("[…]")
        || text.contains("Output too large")
        || text.lines().any(|line| {
            line.contains("truncated") && line.contains(['[', '<', '…'])
                || line.starts_with("[... ") && line.ends_with(" omitted ...]")
        })
}

/// The command failed before any test: it does not exist, or its folder does not.
fn never_started(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "command not found",
        "is not recognized",
        "missing script",
        "no such command",
        "no tests found",
        "no test files found",
        "cannot find path",
        ": cd: ",
    ]
    .iter()
    .any(|sign| lower.contains(sign))
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= LINE_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(LINE_CHARS - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests;
