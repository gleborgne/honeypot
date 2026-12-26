//! A permission request in one short sentence: "dev-1 wants to run cargo test, git diff and 2
//! others". A raw command line starts with its least useful part (`cd …; echo …`) and does not fit
//! a card. For display only: the engine judges the request with `honeypot_permissions`.

use honeypot_core::FOLDER_GRANT;
use honeypot_i18n::{tr, trf, trn};

use crate::viewmodel::{self, PermissionCategory};

/// How many programs the sentence names before "and 2 others".
const NAMED: usize = 3;

/// Programs whose first word says what they do: `cargo test`, `git push`.
const WITH_VERB: &[&str] = &[
    "az", "bun", "cargo", "claude", "codex", "docker", "dotnet", "flutter", "gh", "git", "go",
    "kubectl", "npm", "npx", "pip", "pnpm", "uv", "yarn",
];

/// Programs that run a script: its name says more than theirs.
const WITH_SCRIPT: &[&str] = &[
    "bash",
    "node",
    "powershell",
    "pwsh",
    "python",
    "python3",
    "sh",
];

/// They only prepare the shell: said when nothing else is left.
const SETUP: &[&str] = &[
    "cd", "echo", "export", "printf", "pushd", "popd", "set", "true",
];

/// They read or filter: named after the others.
const READING: &[&str] = &[
    "cat", "cut", "grep", "head", "ls", "pwd", "rg", "sort", "tail", "tr", "uniq", "wc",
];

/// What the agent asks for. `command` is the text of the service, for a request without input.
pub fn permission_sentence(
    agent: &str,
    tool: &str,
    input: &serde_json::Value,
    command: &str,
    reason: &str,
) -> String {
    let facts = viewmodel::permission_facts(tool, input, None);
    let has = |category| facts.categories.contains(&category);
    let say = |key: &str, what: String| trf(key, &[("agent", agent.to_owned()), ("what", what)]);
    let target = facts.target.clone().unwrap_or_default();
    if has(PermissionCategory::RunCommands) {
        let what = programs_text(&target);
        // What cannot be undone comes before the words of the agent.
        return if has(PermissionCategory::DeleteFiles) {
            say("ui.board.ask.delete", what)
        } else if has(PermissionCategory::GitPush) {
            say("ui.board.ask.push", what)
        } else if reason.trim().is_empty() {
            say("ui.board.ask.run", what)
        } else {
            say("ui.board.ask.reason", reason.trim().to_owned())
        };
    }
    if tool == FOLDER_GRANT {
        return say("ui.board.ask.folder", file_name(&target).to_owned());
    }
    if has(PermissionCategory::EditFiles) && !target.is_empty() {
        return say("ui.board.ask.edit", file_name(&target).to_owned());
    }
    if has(PermissionCategory::Network) && !target.is_empty() {
        return say("ui.board.ask.network", target);
    }
    if !command.trim().is_empty() {
        let line = command.trim().lines().next().unwrap_or_default();
        return say("ui.board.ask.run", line.to_owned());
    }
    say("ui.board.ask.tool", tool.to_owned())
}

/// The same as a question to the human, without who asks: "Allow cargo test?".
pub fn permission_question(tool: &str, input: &serde_json::Value, command: &str) -> String {
    let facts = viewmodel::permission_facts(tool, input, None);
    let has = |category| facts.categories.contains(&category);
    let target = facts.target.clone().unwrap_or_default();
    let (key, what) = if has(PermissionCategory::RunCommands) {
        let key = if has(PermissionCategory::DeleteFiles) {
            "ui.glance.allow.delete"
        } else if has(PermissionCategory::GitPush) {
            "ui.glance.allow.push"
        } else {
            "ui.glance.allow.run"
        };
        (key, programs_text(&target))
    } else if tool == FOLDER_GRANT {
        ("ui.glance.allow.folder", file_name(&target).to_owned())
    } else if has(PermissionCategory::EditFiles) && !target.is_empty() {
        ("ui.glance.allow.edit", file_name(&target).to_owned())
    } else if has(PermissionCategory::Network) && !target.is_empty() {
        ("ui.glance.allow.network", target)
    } else if command.trim().is_empty() {
        ("ui.glance.allow.tool", tool.to_owned())
    } else {
        let line = command.trim().lines().next().unwrap_or_default();
        ("ui.glance.allow.run", line.to_owned())
    };
    trf(key, &[("what", what)])
}

/// A checkpoint cannot undo what the agent asks for.
pub fn irreversible(tool: &str, input: &serde_json::Value) -> bool {
    viewmodel::permission_facts(tool, input, None).irreversible
}

/// A command cut to fit a tooltip: `width` characters a line, `max` lines, then "…".
pub fn tooltip_lines(command: &str, width: usize, max: usize) -> Vec<String> {
    let mut lines: Vec<String> = command
        .trim()
        .lines()
        .flat_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            chars
                .chunks(width)
                .map(|part| part.iter().collect())
                .collect::<Vec<String>>()
        })
        .collect();
    if lines.len() > max {
        lines.truncate(max);
        lines.push("…".into());
    }
    lines
}

fn programs_text(line: &str) -> String {
    let programs = programs(line);
    if programs.is_empty() {
        return tr("ui.board.ask.some_command");
    }
    let named = programs[..programs.len().min(NAMED)].join(", ");
    match programs.len().saturating_sub(NAMED) {
        0 => named,
        more => format!("{named} {}", trn("ui.board.ask.others", more)),
    }
}

/// The programs a command line runs, each one once, the most telling first.
fn programs(line: &str) -> Vec<String> {
    let mut found: Vec<(u8, String)> = Vec::new();
    for words in simple_commands(line) {
        if let Some(program) = program(&words)
            && !found.contains(&program)
        {
            found.push(program);
        }
    }
    if found.iter().any(|(rank, _)| *rank < 3) {
        found.retain(|(rank, _)| *rank < 3);
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, name)| name).collect()
}

/// The rank and the name of one simple command. `None`: it runs nothing by itself.
fn program(words: &[String]) -> Option<(u8, String)> {
    let mut words = words
        .iter()
        .map(|w| w.trim_start_matches(['(', '{', '!', '$', '`']))
        .filter(|w| !w.is_empty())
        .skip_while(|w| {
            matches!(*w, "do" | "then" | "else" | "if" | "while" | "until") || is_assignment(w)
        })
        .peekable();
    let first = words.next()?.trim_end_matches([')', '`']);
    if matches!(first, "for" | "done" | "fi" | "case" | "esac" | "}" | "") {
        return None;
    }
    let name = file_name(first).trim_end_matches(".exe").to_owned();
    let detail = if WITH_VERB.contains(&name.as_str()) {
        words.next().filter(|w| !w.starts_with('-'))
    } else if WITH_SCRIPT.contains(&name.as_str()) {
        words.next().filter(|w| !w.starts_with('-')).map(file_name)
    } else {
        None
    };
    let detail = detail.map(|d| d.trim_end_matches([')', '`']));
    let rank = match (name.as_str(), detail) {
        ("rm" | "rmdir" | "del" | "Remove-Item", _) | ("git", Some("push" | "rm")) => 0,
        (n, _) if SETUP.contains(&n) => 3,
        (n, _) if READING.contains(&n) => 2,
        _ => 1,
    };
    Some((
        rank,
        match detail {
            Some(detail) => format!("{name} {detail}"),
            None => name,
        },
    ))
}

/// `NAME=value` before a command.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The words of each command between `;`, `|`, `&` and line ends. Quoted text stays in one word,
/// and the body of a here-document is no command.
fn simple_commands(line: &str) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut heredoc: Option<String> = None;
    let mut rest = line.chars().peekable();
    let end_word = |word: &mut String, out: &mut Vec<Vec<String>>| {
        if !word.is_empty() {
            out.last_mut()
                .expect("never empty")
                .push(std::mem::take(word));
        }
    };
    while let Some(ch) = rest.next() {
        match (quote, ch) {
            (Some(q), _) if ch == q => quote = None,
            (Some(_), _) => word.push(ch),
            (None, '\'' | '"') => quote = Some(ch),
            // `2>&1`: not the end of a command.
            (None, '&') if word.ends_with('>') => word.push(ch),
            (None, ';' | '|' | '&' | '\n') => {
                end_word(&mut word, &mut out);
                if let Some(at) = out
                    .last()
                    .and_then(|words| words.iter().position(|w| w.starts_with("<<")))
                {
                    let words = &out[out.len() - 1];
                    let mark = words[at].trim_start_matches(['<', '-']);
                    let mark = match mark {
                        "" => words.get(at + 1).map_or("", String::as_str),
                        mark => mark,
                    };
                    heredoc = Some(mark.to_owned()).filter(|mark| !mark.is_empty());
                }
                if ch == '\n'
                    && let Some(mark) = heredoc.take()
                {
                    loop {
                        let body: String = rest.by_ref().take_while(|c| *c != '\n').collect();
                        if body.trim() == mark || rest.peek().is_none() {
                            break;
                        }
                    }
                }
                out.push(Vec::new());
            }
            (None, c) if c.is_whitespace() => end_word(&mut word, &mut out),
            (None, c) => word.push(c),
        }
    }
    end_word(&mut word, &mut out);
    out.retain(|words| !words.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_telling_programs_come_first() {
        assert_eq!(
            programs(
                "cat a.txt; cd /c/x && CARGO_TARGET_DIR=C:/t cargo test --workspace 2>&1 | \
                 grep -E \"a|b; rm c\" -A6; git diff --stat; cargo test -p x"
            ),
            ["cargo test", "git diff", "cat", "grep"]
        );
        assert_eq!(
            programs("cd \"$(mktemp -d)\"; echo '{\"a\":\"b; c\"}' | codex exec"),
            ["codex exec"]
        );
        assert_eq!(
            programs("python C:/tmp/edit3.py && ls"),
            ["python edit3.py", "ls"]
        );
        assert_eq!(programs("ls; git push origin main"), ["git push", "ls"]);
        // Only the setup is left: better than nothing.
        assert_eq!(programs("cd src"), ["cd"]);
        assert!(programs("  ").is_empty());
    }

    #[test]
    fn a_tooltip_says_when_it_is_cut() {
        assert_eq!(tooltip_lines("abcde\nf", 3, 5), ["abc", "de", "f"]);
        assert_eq!(tooltip_lines("abcdef", 2, 2), ["ab", "cd", "…"]);
    }

    #[test]
    fn a_loop_and_a_here_document_say_what_they_run() {
        assert_eq!(programs("for f in *.rs; do rustfmt $f; done"), ["rustfmt"]);
        assert_eq!(
            programs("python - <<'EOF'\nimport os; rm = 1\nEOF\ncargo fmt"),
            ["python", "cargo fmt"]
        );
    }

    #[test]
    fn the_sentence_names_the_file_and_warns_first() {
        let say = |tool: &str, input: serde_json::Value, reason: &str| {
            permission_sentence("dev-1", tool, &input, "", reason)
        };
        let edit = say("Write", json!({ "file_path": "C:\\tmp\\a\\edit3.py" }), "");
        assert!(edit.contains("dev-1") && edit.contains("edit3.py") && !edit.contains("tmp"));
        let run = say("Bash", json!({ "command": "cargo test" }), "Runs the tests");
        assert!(run.contains("Runs the tests"));
        // The words of the agent never hide a deletion.
        let delete = json!({ "command": "cd x; rm -rf target" });
        assert!(say("Bash", delete.clone(), "Cleans up").contains("rm"));
        assert!(irreversible("Bash", &delete));
        assert!(!irreversible("Bash", &json!({ "command": "ls" })));
        assert!(say("mcp__x__y", json!({}), "").contains("mcp__x__y"));
    }
}
