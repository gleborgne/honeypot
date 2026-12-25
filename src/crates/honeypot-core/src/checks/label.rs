//! How a test command that the project does not declare is called: its program and what it is
//! asked to do. Its arguments may hold a secret, and the name goes to the phones, to the logbook
//! and to the concierge.

use serde::{Deserialize, Deserializer};

use super::commands::{base_name, program_of};
use crate::projection::{TestResult, TestSource};

/// Programs that run the tests by themselves.
const ALONE: &[&str] = &["vitest", "jest", "pytest", "py.test"];

/// `None` when nothing in it runs tests.
pub(super) fn label(words: &[String]) -> Option<String> {
    let (program, rest) = words.split_first()?;
    let program = program.as_str();
    let found = |among: &[&str]| rest.iter().find(|word| among.contains(&word.as_str()));
    // The program another one starts.
    let started = || {
        (0..rest.len()).find_map(|at| {
            let name = base_name(&rest[at]);
            let runs = ALONE.contains(&name.as_str()) || name.starts_with("python");
            runs.then(|| label(&program_of(&rest[at..])))?
        })
    };
    let after =
        |inner: Option<String>, between: &str| Some(format!("{program}{between} {}", inner?));
    match program {
        _ if ALONE.contains(&program) => Some(program.to_owned()),
        "cargo" => Some(match found(&["test", "t", "nextest"])?.as_str() {
            "nextest" => "cargo nextest run".to_owned(),
            _ => "cargo test".to_owned(),
        }),
        "go" | "dotnet" => found(&["test"]).map(|_| format!("{program} test")),
        "python" | "python3" | "py" => found(&["pytest"]).map(|_| format!("{program} -m pytest")),
        "uv" | "poetry" => after(started(), " run"),
        "npx" | "bunx" => after(started(), ""),
        "npm" | "pnpm" | "yarn" => {
            let script = rest.iter().find(|word| {
                matches!(word.as_str(), "test" | "t" | "tst") || word.starts_with("test:")
            });
            match script {
                _ if found(&["exec", "dlx", "x"]).is_some() => after(started(), " exec"),
                Some(script) if script.starts_with("test:") => {
                    Some(format!("{program} run {script}"))
                }
                Some(_) => Some(format!("{program} test")),
                None => after(started(), ""),
            }
        }
        _ => None,
    }
}

/// The names of several commands, each once.
pub(super) fn labels<'a>(commands: impl Iterator<Item = &'a [String]>) -> String {
    let mut names: Vec<String> = Vec::new();
    for words in commands {
        let name = label(words).or_else(|| words.first().cloned());
        names.extend(name.filter(|name| !names.contains(name)));
    }
    names.join(" && ")
}

/// A name of an older journal: the whole command, its words joined.
fn cleaned(name: &str) -> String {
    let commands: Vec<Vec<String>> = name
        .split(" && ")
        .map(|command| command.split_whitespace().map(str::to_owned).collect())
        .collect();
    let known = commands.iter().map(Vec::as_slice);
    let known: Vec<&[String]> = known.filter(|words| label(words).is_some()).collect();
    if known.is_empty() {
        let first = name.split_whitespace().next();
        return first.unwrap_or_default().to_owned();
    }
    labels(known.into_iter())
}

/// What a journal or an answer holds of a [`TestResult`].
#[derive(Deserialize)]
struct Recorded {
    passed: bool,
    #[serde(default)]
    count: Option<u32>,
    #[serde(default)]
    failed: Option<u32>,
    #[serde(default)]
    name: Option<String>,
    at: jiff::Timestamp,
    source: TestSource,
    #[serde(default)]
    changes_since: u32,
}

impl<'de> Deserialize<'de> for TestResult {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let read = Recorded::deserialize(deserializer)?;
        let name = read.name.map(|name| match read.source {
            TestSource::Recognised => cleaned(&name),
            // The project chose it.
            TestSource::Declared => name,
        });
        Ok(Self {
            passed: read.passed,
            count: read.count,
            failed: read.failed,
            name,
            at: read.at,
            source: read.source,
            changes_since: read.changes_since,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_command_loses_its_arguments_when_it_is_read() {
        let read = |name: &str, source: &str| {
            let read: TestResult = serde_json::from_value(serde_json::json!({
                "passed": true, "name": name, "at": "2026-12-01T10:00:00Z", "source": source,
            }))
            .unwrap();
            read.name.unwrap()
        };
        for (name, expected) in [
            ("go test -args -token=PRIVATE", "go test"),
            ("pytest --help-me PRIVATE", "pytest"),
            ("cargo test -p a && cargo test -p b", "cargo test"),
            ("go test -run a && PRIVATE", "go test"),
            ("npm run test:unit -- PRIVATE", "npm run test:unit"),
            ("something PRIVATE", "something"),
        ] {
            assert_eq!(read(name, "recognised"), expected);
            assert_eq!(read(expected, "recognised"), expected);
        }
        assert_eq!(read("unit tests of go", "declared"), "unit tests of go");
    }
}
