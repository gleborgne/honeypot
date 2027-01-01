//! Which commands are checks: those the project declares, then a short list of test runners.

use super::label::{TAKES_A_WORD, labels};
use super::shell::{Command, Link, Shell, split};
use super::{Exit, Printed, Runner, SeenCheck};
use crate::projection::TestSource;

/// Programs that only start another one.
const LAUNCHERS: &[&str] = &["env", "time", "nice", "nohup", "command", "exec", "winpty"];
/// Commands around a check that change nothing to its result.
const NEUTRAL: &[&str] = &[
    "cd",
    "pushd",
    "popd",
    "set-location",
    "export",
    "set",
    "source",
    ".",
    "echo",
    "printf",
    "true",
    "sleep",
    "write-host",
    "write-output",
];
/// Filters that show the end of what they get.
const LAST_LINES: &[&str] = &["tail"];
const EVERYTHING: &[&str] = &["tee", "cat", "tee-object", "out-string", "out-host"];
const SEARCHES: &[&str] = &["grep", "egrep", "rg", "findstr", "select-string", "sls"];

/// The check a command line runs, if it is one: `declared` first, by name and command.
pub(super) fn recognise(line: &str, shell: Shell, declared: &[(&str, &str)]) -> Option<SeenCheck> {
    let commands = unwrapped(line, shell)?;
    // In a declared command, the folder is the one of its repository.
    let steps: Vec<Vec<String>> = commands.iter().map(|c| program_of(&c.words)).collect();
    let places: Vec<usize> = (0..steps.len())
        .filter(|at| !is_neutral(&steps[*at]))
        .collect();
    let plain: Vec<&Vec<String>> = places.iter().map(|at| &steps[*at]).collect();

    let ours = declared.iter().find_map(|(name, command)| {
        let wanted: Vec<Vec<String>> = split(command, shell)?
            .iter()
            .map(|c| program_of(&c.words))
            .filter(|words| !is_neutral(words))
            .collect();
        if wanted.is_empty() {
            return None;
        }
        let at = plain
            .windows(wanted.len())
            .position(|run| run.iter().zip(&wanted).all(|(a, b)| *a == b))?;
        Some((*name, *command, places[at..at + wanted.len()].to_vec()))
    });
    if let Some((name, command, at)) = ours {
        let runners: Vec<Runner> = at.iter().filter_map(|n| runner(&steps[*n])).collect();
        return Some(SeenCheck {
            name: name.to_owned(),
            key: declared_key(name),
            source: TestSource::Declared,
            is_test: !runners.is_empty() || is_test(name, command),
            runner: single(&runners).unwrap_or(Runner::Any),
            exit: exit_of(&commands, &steps, &at),
            printed: printed(&commands, &steps, &at),
        });
    }

    let found: Vec<(usize, Runner)> = steps
        .iter()
        .enumerate()
        .filter_map(|(at, words)| Some((at, runner(words)?)))
        .collect();
    let at: Vec<usize> = found.iter().map(|(at, _)| *at).collect();
    let runners: Vec<Runner> = found.iter().map(|(_, runner)| *runner).collect();
    let whole = at
        .iter()
        .map(|at| steps[*at].join(" "))
        .collect::<Vec<_>>()
        .join(" && ");
    let first = *at.first()?;
    let folder = commands[..first]
        .iter()
        .rev()
        .find_map(|c| folder_of(&program_of(&c.words)));
    Some(SeenCheck {
        key: match folder {
            Some(folder) => format!("{whole} @{folder}"),
            None => whole,
        },
        name: labels(at.iter().map(|at| steps[*at].as_slice())),
        source: TestSource::Recognised,
        is_test: true,
        runner: single(&runners).unwrap_or(Runner::Any),
        exit: exit_of(&commands, &steps, &at),
        printed: printed(&commands, &steps, &at),
    })
}

pub(super) fn declared_key(name: &str) -> String {
    format!("check:{name}")
}

/// Whether a check the project declares tests something: a build, a format or a type check
/// that passes says nothing about the tests. The words of its name win over its command.
pub(super) fn is_test(name: &str, command: &str) -> bool {
    const TESTS: &[&str] = &[
        "test",
        "tests",
        "testing",
        "spec",
        "specs",
        "e2e",
        "jest",
        "vitest",
        "pytest",
        "nextest",
        "unittest",
        "mocha",
        "playwright",
        "tox",
    ];
    const OTHERS: &[&str] = &[
        "build",
        "compile",
        "lint",
        "linter",
        "fmt",
        "format",
        "formatting",
        "types",
        "typecheck",
        "tsc",
        "clippy",
        "style",
        "eslint",
        "prettier",
        "vet",
    ];
    let has = |text: &str, list: &[&str]| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| list.contains(&word))
    };
    [name, command]
        .iter()
        .find_map(|text| match () {
            () if has(text, TESTS) => Some(true),
            () if has(text, OTHERS) => Some(false),
            () => None,
        })
        .unwrap_or(true)
}

fn single(runners: &[Runner]) -> Option<Runner> {
    let first = *runners.first()?;
    runners.iter().all(|r| *r == first).then_some(first)
}

/// The commands of a line, or those of the shell it starts (`bash -lc "…"`).
fn unwrapped(line: &str, shell: Shell) -> Option<Vec<Command>> {
    let commands = split(line, shell)?;
    let [only] = commands.as_slice() else {
        return Some(commands);
    };
    let words = program_of(&only.words);
    let (inner, takes) = match words.first().map(String::as_str) {
        Some("bash" | "sh" | "zsh") => (Shell::Posix, "c"),
        Some("pwsh" | "powershell") => (Shell::PowerShell, "command"),
        Some("cmd") => (Shell::Posix, "/c"),
        _ => return Some(commands),
    };
    let at = words.iter().position(|word| {
        let word = word.to_ascii_lowercase();
        match inner {
            Shell::Posix if takes == "/c" => word == takes,
            // `-c`, `-lc`
            Shell::Posix => word.starts_with('-') && !word.starts_with("--") && word.ends_with('c'),
            Shell::PowerShell => word == "-command" || word == "-c",
        }
    })?;
    split(&words[at + 1..].join(" "), inner)
}

/// A command from its program on: no variable before it, no launcher, no path or extension.
pub(super) fn program_of(words: &[String]) -> Vec<String> {
    let mut rest = words;
    loop {
        let Some(first) = rest.first() else {
            return Vec::new();
        };
        let program = base_name(first);
        rest = match () {
            // `CI=1 cargo test`; alone, it is a command of its own.
            () if is_assignment(first) && rest.len() > 1 => &rest[1..],
            () if LAUNCHERS.contains(&program.as_str()) && rest.len() > 1 => {
                let options = rest[1..].iter().take_while(|w| w.starts_with('-')).count();
                &rest[1 + options..]
            }
            () if program == "timeout" && rest.len() > 2 => {
                let options = rest[1..].iter().take_while(|w| w.starts_with('-')).count();
                rest.get(options + 2..).unwrap_or_default()
            }
            () => {
                return std::iter::once(program)
                    .chain(rest[1..].iter().cloned())
                    .collect();
            }
        };
    }
}

pub(super) fn base_name(word: &str) -> String {
    if word.starts_with('$') || is_assignment(word) {
        return word.to_owned();
    }
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = if name.is_empty() { word } else { name };
    let lower = name.to_ascii_lowercase();
    for extension in [".exe", ".cmd", ".bat", ".ps1"] {
        if let Some(bare) = lower.strip_suffix(extension) {
            return bare.to_owned();
        }
    }
    lower
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn is_neutral(words: &[String]) -> bool {
    let Some(program) = words.first() else {
        return true;
    };
    // `$env:CI = "1"`
    let sets = program.starts_with('$')
        && (program.contains('=') || words.get(1).is_some_and(|word| word.starts_with('=')));
    sets || NEUTRAL.contains(&program.as_str()) || is_assignment(program)
}

/// The last part of the folder a command goes to.
fn folder_of(words: &[String]) -> Option<String> {
    if !matches!(words.first()?.as_str(), "cd" | "pushd" | "set-location") {
        return None;
    }
    let path = words[1..].iter().rfind(|word| !word.starts_with('-'))?;
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?;
    (!name.is_empty()).then(|| name.to_lowercase())
}

/// What the exit status of the whole line says about the checks at `at`.
fn exit_of(commands: &[Command], steps: &[Vec<String>], at: &[usize]) -> Exit {
    // `$?` of a pipe is that of its last command, unless the shell was told otherwise.
    let pipefail = steps.iter().any(|words| {
        words.first().is_some_and(|w| w == "set") && words.iter().any(|w| w == "pipefail")
    });
    let (Some(first), Some(last)) = (at.first(), at.last()) else {
        return Exit::Hidden;
    };
    let end = commands.len() - 1;
    let shown = commands.iter().enumerate().all(|(n, command)| {
        match command.link {
            Some(Link::Or | Link::Background) => false,
            // A failure before the first check stops nothing it should not.
            Some(Link::Then) => n < *first,
            Some(Link::Pipe) => pipefail && n >= *first,
            Some(Link::And) => true,
            None => n == end,
        }
    });
    if !shown {
        return Exit::Hidden;
    }
    let others = steps.iter().enumerate().any(|(n, words)| {
        !at.contains(&n) && !(is_neutral(words) || pipefail && n > *last && is_filter(words))
    });
    if others { Exit::Success } else { Exit::Both }
}

fn is_filter(words: &[String]) -> bool {
    words.first().is_some_and(|program| {
        let program = program.as_str();
        LAST_LINES.contains(&program) || EVERYTHING.contains(&program)
    })
}

/// How much of what the checks print is left after the pipes that follow them.
fn printed(commands: &[Command], steps: &[Vec<String>], at: &[usize]) -> Printed {
    if at.iter().any(|n| commands[*n].redirected) {
        return Printed::Unknown;
    }
    let mut all = at.iter().map(|n| printed_by(commands, steps, *n));
    let first = all.next().unwrap_or(Printed::All);
    // Each one must show its own failures: filters that differ do not say which one hid them, and
    // the end of an output says nothing of one that printed no end.
    let same = all.all(|next| next == first);
    match first {
        Printed::End if at.len() > 1 => Printed::Unknown,
        first if same => first,
        _ => Printed::Unknown,
    }
}

fn printed_by(commands: &[Command], steps: &[Vec<String>], at: usize) -> Printed {
    let mut out = Printed::All;
    let mut n = at;
    while commands[n].link == Some(Link::Pipe) && n + 1 < steps.len() {
        n += 1;
        let next = through(&steps[n]);
        out = match (out, next) {
            (kept, Printed::All) => kept,
            (Printed::All, next) => next,
            // The end of the lines that were kept.
            (kept @ Printed::Lines { .. }, Printed::End) => kept,
            _ => Printed::Unknown,
        };
    }
    out
}

fn through(words: &[String]) -> Printed {
    let Some(program) = words.first().map(String::as_str) else {
        return Printed::Unknown;
    };
    if EVERYTHING.contains(&program) {
        return Printed::All;
    }
    if LAST_LINES.contains(&program) {
        return Printed::End;
    }
    if matches!(program, "select-object" | "select") {
        let last = words
            .iter()
            .any(|w| w.to_ascii_lowercase().starts_with("-l"));
        return if last { Printed::End } else { Printed::Unknown };
    }
    if SEARCHES.contains(&program) {
        return searched(program, &words[1..]);
    }
    Printed::Unknown
}

/// The words a search keeps, when they can be read as such.
fn searched(program: &str, arguments: &[String]) -> Printed {
    let mut any_case = matches!(program, "select-string" | "sls");
    let mut pattern: Option<&str> = None;
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        let lower = word.to_ascii_lowercase();
        let short = |letters: &str| {
            word.strip_prefix('-')
                .is_some_and(|o| !o.is_empty() && o.chars().all(|c| letters.contains(c)))
        };
        match () {
            () if matches!(word.as_str(), "-e" | "--regexp") || lower == "-pattern" => {
                if pattern.is_some() {
                    return Printed::Unknown;
                }
                pattern = words.next().map(String::as_str);
            }
            () if matches!(word.as_str(), "-A" | "-B" | "-C") || lower == "-context" => {
                words.next();
            }
            () if lower == "/i" && program == "findstr" => any_case = true,
            () if short("EinhFPABC0123456789") => any_case |= word.contains('i'),
            // Another option may count, invert or stop early.
            () if word.starts_with('-') || lower.starts_with('/') => return Printed::Unknown,
            () if pattern.is_none() => pattern = Some(word),
            // A file: it does not read the check.
            () => return Printed::Unknown,
        }
    }
    let words = pattern
        .unwrap_or_default()
        .replace("\\|", "|")
        .split('|')
        // `^error`: at the start of a line.
        .filter(|w| {
            let word = w.strip_prefix('^').unwrap_or(w);
            !word.is_empty() && !word.contains(['[', '*', '+', '.', '\\', '?', '^', '$', '('])
        })
        .map(str::to_owned)
        .collect();
    Printed::Lines { words, any_case }
}

/// The test runner a command starts.
fn runner(words: &[String]) -> Option<Runner> {
    let (program, rest) = words.split_first()?;
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let has = |options: &[&str]| rest.iter().any(|word| options.contains(word));
    if has(&["--help", "-h", "--version"]) {
        return None;
    }
    let started = |rest: &[&str]| {
        let words: Vec<String> = rest.iter().map(|w| (*w).to_owned()).collect();
        runner(&program_of(&words))
    };
    match program.as_str() {
        "cargo" => {
            let rest = after_options(&rest, &["--config", "-C", "--color", "-Z"]);
            let rest = match rest.split_first() {
                Some((toolchain, rest)) if toolchain.starts_with('+') => {
                    after_options(rest, &["--config", "-C", "--color", "-Z"])
                }
                _ => rest,
            };
            match rest {
                ["test" | "t", ..] if !has(&["--no-run", "--list"]) => Some(Runner::Cargo),
                ["nextest", "run" | "r", ..] if !has(&["--no-run"]) => Some(Runner::Nextest),
                _ => None,
            }
        }
        "npm" | "pnpm" | "yarn" => {
            let takes = TAKES_A_WORD;
            let mut rest = after_options(&rest, takes);
            if let ["workspace", _, others @ ..] = rest {
                rest = others;
            }
            let is_test = |name: &str| {
                name == "test" || name.starts_with("test:") && !name.ends_with("watch")
            };
            match rest {
                ["test" | "t" | "tst", ..] => Some(Runner::Any),
                ["run" | "run-script", others @ ..] => after_options(others, takes)
                    .first()
                    .is_some_and(|name| is_test(name))
                    .then_some(Runner::Any),
                ["exec" | "dlx" | "x", others @ ..] => {
                    started(after_options(others, &["-p", "--package"]))
                }
                [name, ..] if program != "npm" && is_test(name) => Some(Runner::Any),
                ["vitest" | "jest", ..] if program != "npm" => started(rest),
                _ => None,
            }
        }
        "npx" | "bunx" => started(after_options(&rest, &["-p", "--package"])),
        "uv" | "poetry" => match rest.as_slice() {
            ["run", others @ ..] => started(after_options(
                others,
                &["--with", "--python", "-p", "--group", "--extra"],
            )),
            _ => None,
        },
        "vitest" => {
            let other = matches!(rest.first(), Some(&("list" | "bench" | "init" | "watch")));
            (!other && !has(&["--watch", "-w"])).then_some(Runner::Vitest)
        }
        "jest" => (!has(&[
            "--listTests",
            "--showConfig",
            "--init",
            "--watch",
            "--watchAll",
        ]))
        .then_some(Runner::Jest),
        "pytest" | "py.test" => {
            (!has(&["--collect-only", "--co", "--fixtures", "--markers"])).then_some(Runner::Pytest)
        }
        "python" | "python3" | "py" => {
            let at = rest.iter().position(|word| *word == "-m")?;
            (rest[..at].iter().all(|w| w.starts_with('-')) && rest.get(at + 1) == Some(&"pytest"))
                .then(|| started(&rest[at + 1..]))?
        }
        "dotnet" => (rest.first() == Some(&"test") && !has(&["-t", "--list-tests"]))
            .then_some(Runner::Dotnet),
        "go" => {
            let rest = after_options(&rest, &["-C"]);
            let lists = rest.iter().any(|w| w.starts_with("-list") || *w == "-c");
            (rest.first() == Some(&"test") && !lists).then_some(Runner::Go)
        }
        _ => None,
    }
}

/// `words` without the options they start with; those of `takes` have a value.
fn after_options<'a, 'b>(mut words: &'a [&'b str], takes: &[&str]) -> &'a [&'b str] {
    while let Some((first, rest)) = words.split_first() {
        if !first.starts_with('-') {
            break;
        }
        words = if takes.contains(first) {
            rest.get(1..).unwrap_or_default()
        } else {
            rest
        };
    }
    words
}
