//! Commands that start another agent outside HoneyPot (spec §5).
//!
//! `codex exec "review this"` or an Orca worker does the work, but nobody sees it in HoneyPot
//! and its result never comes back to the agent that asked. `spawn_agent` is the way.
//!
//! The reading of the line is tolerant, unlike [`crate::commands::split`]: a line that cannot be
//! split safely (a `$( )`, a heredoc, a variable) may still start an agent. What is only text
//! (a quoted message, the body of a heredoc, a comment) never counts. It is a guard rail for
//! agents that follow an old habit, not a sandbox.

use honeypot_config::model::{PermissionPolicy, PermissionRule};
use serde_json::Value;

use crate::commands::Dialect;
use crate::{command_text, glob_match};

/// Lines in lines (`bash -c "…"`, `$(…)`) are read this deep.
const MAX_NESTING: u8 = 4;

/// The agents a terminal can start.
const AGENTS: &[&str] = &[
    "codex",
    "claude",
    "opencode",
    "pi",
    "agy",
    "gemini",
    "copilot",
    "cursor-agent",
];
/// Words of a shell that come before a command.
const KEYWORDS: &[&str] = &[
    "!", "if", "then", "else", "elif", "do", "while", "until", "time", "exec", "command",
    "builtin", "nohup", "call",
];
/// Programs that run the command they are given.
const WRAPPERS: &[&str] = &[
    "env", "sudo", "nice", "stdbuf", "setsid", "winpty", "timeout", "xargs", "npx", "bunx", "pnpx",
];
/// Package managers that do so with a sub-command.
const RUNNERS: &[(&str, &str)] = &[
    ("npm", "exec"),
    ("pnpm", "dlx"),
    ("pnpm", "exec"),
    ("yarn", "dlx"),
    ("bun", "x"),
];
/// Options of `codex` followed by a value, which is no sub-command.
const CODEX_VALUES: &[&str] = &[
    "-m",
    "--model",
    "-c",
    "--config",
    "-C",
    "--cd",
    "-p",
    "--profile",
    "-s",
    "--sandbox",
    "-a",
    "--ask-for-approval",
    "-i",
    "--image",
    "--add-dir",
    "--enable",
    "--disable",
];

/// The commands of a tool call that start an agent, as text.
pub fn started_agents(tool: &str, input: &Value) -> Vec<String> {
    let Some(line) = command_text(input) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    read(&line, Dialect::of_tool(tool), 0, &mut found);
    found
}

/// The call starts an agent that no pattern of `run_commands` names. `run_commands: allow` says
/// nothing of it: a pattern (`codex exec *`, or `*`) does.
pub fn starts_unnamed_agent(policy: &PermissionPolicy, tool: &str, input: &Value) -> bool {
    let started = started_agents(tool, input);
    if started.is_empty() {
        return false;
    }
    let Some(PermissionRule::Patterns(patterns)) = &policy.run_commands else {
        return true;
    };
    let line = command_text(input).unwrap_or_default();
    if patterns.iter().any(|p| p == line.trim()) {
        return false;
    }
    !started
        .iter()
        .all(|command| patterns.iter().any(|p| glob_match(p, command)))
}

fn read(line: &str, dialect: Dialect, nesting: u8, found: &mut Vec<String>) {
    if nesting > MAX_NESTING {
        return;
    }
    let mut words = Words::new(line, dialect);
    words.read();
    for nested in &words.nested {
        read(nested, dialect, nesting + 1, found);
    }
    for command in &words.commands {
        judge(command, dialect, nesting, found);
    }
}

fn judge(command: &[String], dialect: Dialect, nesting: u8, found: &mut Vec<String>) {
    let command = unwrapped(command);
    let Some((first, args)) = command.split_first() else {
        return;
    };
    let program = program_name(first);
    if program == "eval" {
        read(&args.join(" "), dialect, nesting + 1, found);
        return;
    }
    if program == "start-process" {
        // `Start-Process codex -ArgumentList 'exec', 'review'`.
        let words: Vec<String> = args
            .iter()
            .filter(|w| !["-filepath", "-argumentlist"].contains(&w.to_lowercase().as_str()))
            .flat_map(|w| w.split([' ', ',']))
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        if nesting < MAX_NESTING {
            judge(&words, dialect, nesting + 1, found);
        }
        return;
    }
    if let Some((line, dialect)) = shell_line(&program, args) {
        read(&line, dialect, nesting + 1, found);
        return;
    }
    if starts_agent(&program, first, args) {
        found.push(command.join(" "));
    }
}

/// The line a shell is given (`bash -c "…"`).
fn shell_line(program: &str, args: &[String]) -> Option<(String, Dialect)> {
    let after = |flags: &[&str]| {
        let at = args
            .iter()
            .position(|a| flags.contains(&a.to_lowercase().as_str()))?;
        args.get(at + 1..).filter(|rest| !rest.is_empty())
    };
    match program {
        "bash" | "sh" | "zsh" | "dash" => Some((
            after(&["-c", "-lc", "-ic", "-lic"])?[0].clone(),
            Dialect::Posix,
        )),
        "pwsh" | "powershell" => Some((after(&["-command", "-c"])?.join(" "), Dialect::PowerShell)),
        "cmd" => Some((after(&["/c", "/k"])?.join(" "), Dialect::Unknown)),
        _ => None,
    }
}

fn starts_agent(program: &str, written: &str, args: &[String]) -> bool {
    let has = |flags: &[&str]| args.iter().any(|a| flags.contains(&a.as_str()));
    if has(&["--help", "-h", "--version", "-V"]) {
        return false;
    }
    match program {
        "codex" => matches!(codex_subcommand(args), Some("exec" | "e" | "review")),
        "claude" | "pi" | "cursor-agent" => has(&["-p", "--print"]),
        "opencode" => {
            args.iter()
                .find(|a| !a.starts_with('-'))
                .map(String::as_str)
                == Some("run")
        }
        "agy" | "gemini" | "copilot" => has(&["-p", "--print", "--prompt"]),
        // The path of `orca` is often kept in a variable.
        _ if program.starts_with("orca") || written.starts_with('$') => orca_starts_agent(args),
        _ => false,
    }
}

fn codex_subcommand(args: &[String]) -> Option<&str> {
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if CODEX_VALUES.contains(&arg) {
            args.next();
        } else if !arg.starts_with('-') {
            return Some(arg);
        }
    }
    None
}

fn orca_starts_agent(args: &[String]) -> bool {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let value = |option: &str| {
        words.iter().enumerate().find_map(|(i, w)| {
            let rest = w.strip_prefix(option)?;
            match rest.strip_prefix('=') {
                Some(value) => Some(value),
                None if rest.is_empty() => words.get(i + 1).copied(),
                None => None,
            }
        })
    };
    match words.as_slice() {
        ["orchestration", "worker-start" | "dispatch", ..] => true,
        ["worktree" | "terminal", "create" | "split", ..] => {
            value("--agent").is_some()
                || value("--command")
                    .and_then(|c| c.split_whitespace().next())
                    .is_some_and(|p| AGENTS.contains(&program_name(p).as_str()))
        }
        _ => false,
    }
}

/// `C:\bin\codex.cmd`, `@openai/codex@latest`: `codex`.
fn program_name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.split('@').find(|p| !p.is_empty()).unwrap_or(name);
    let name = name.to_ascii_lowercase();
    let name = [".exe", ".cmd", ".ps1", ".bat"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(&name);
    match name {
        "claude-code" => "claude".to_owned(),
        "opencode-ai" => "opencode".to_owned(),
        name => name.to_owned(),
    }
}

/// `NAME=value`, `$env:NAME=value`.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let name = name.strip_prefix('$').unwrap_or(name);
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
    })
}

/// The command without what comes before it: assignments, words of the shell, wrappers.
fn unwrapped(mut words: &[String]) -> &[String] {
    while let Some(first) = words.first() {
        // PowerShell: `$answer = codex exec …`.
        if first.starts_with('$') && words.get(1).is_some_and(|w| w == "=") {
            words = &words[2..];
            continue;
        }
        let program = program_name(first);
        let second = words.get(1).map(String::as_str).unwrap_or_default();
        let runner = RUNNERS.contains(&(program.as_str(), second));
        if runner || WRAPPERS.contains(&program.as_str()) {
            words = &words[if runner { 2 } else { 1 }..];
            let is_option = |w: &String| {
                w.starts_with('-')
                    // `timeout 300`, `nice -n 5`.
                    || (!runner && w.starts_with(|c: char| c.is_ascii_digit()))
            };
            let skipped = words.iter().take_while(|w| is_option(w)).count();
            words = &words[skipped..];
        } else if is_assignment(first) || KEYWORDS.contains(&program.as_str()) {
            words = &words[1..];
        } else {
            break;
        }
    }
    words
}

/// The words of the commands of a line, whatever the line holds.
struct Words {
    chars: Vec<char>,
    dialect: Dialect,
    at: usize,
    /// The word being read, if one is open (even empty, after `''`).
    word: Option<String>,
    command: Vec<String>,
    commands: Vec<Vec<String>>,
    /// Lines found in `$(…)` and backticks.
    nested: Vec<String>,
    /// The heredocs whose body starts on the next line.
    heredocs: Vec<String>,
}

impl Words {
    fn new(line: &str, dialect: Dialect) -> Self {
        Self {
            chars: line.chars().collect(),
            dialect,
            at: 0,
            word: None,
            command: Vec::new(),
            commands: Vec::new(),
            nested: Vec::new(),
            heredocs: Vec::new(),
        }
    }

    fn peek(&self, after: usize) -> Option<char> {
        self.chars.get(self.at + after).copied()
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_default().push(c);
    }

    fn end_word(&mut self) {
        self.command.extend(self.word.take());
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.command.is_empty() {
            self.commands.push(std::mem::take(&mut self.command));
        }
    }

    fn escape(&self) -> Option<char> {
        match self.dialect {
            Dialect::Posix => Some('\\'),
            Dialect::PowerShell => Some('`'),
            Dialect::Unknown => None,
        }
    }

    fn read(&mut self) {
        while let Some(c) = self.peek(0) {
            let next = self.peek(1);
            match c {
                _ if Some(c) == self.escape() => {
                    // Before a new line, the command goes on.
                    if let Some(next) = next.filter(|c| !matches!(c, '\n' | '\r')) {
                        self.push(next);
                    }
                    self.at += 2;
                    if next == Some('\r') && self.peek(0) == Some('\n') {
                        self.at += 1;
                    }
                }
                '@' if self.dialect == Dialect::PowerShell
                    && self.word.is_none()
                    && matches!(next, Some('\'' | '"')) =>
                {
                    self.here_string(next.unwrap_or('\''));
                }
                '\'' => {
                    self.word.get_or_insert_default();
                    self.at += 1;
                    while let Some(c) = self.peek(0) {
                        self.at += 1;
                        if c == '\'' {
                            break;
                        }
                        self.push(c);
                    }
                }
                '"' => self.double_quoted(),
                '$' if next == Some('(') => self.substitution(),
                '`' if self.dialect == Dialect::Posix => self.backticks(),
                ' ' | '\t' | '\r' => {
                    self.end_word();
                    self.at += 1;
                }
                '\n' => {
                    self.end_command();
                    self.at += 1;
                    self.skip_heredocs();
                }
                ';' | '|' | '&' | '(' | ')' => {
                    self.end_command();
                    self.at += 1;
                }
                '{' | '}' if self.word.is_none() || self.dialect == Dialect::PowerShell => {
                    self.end_command();
                    self.at += 1;
                }
                '>' => {
                    self.end_word();
                    self.at += 1;
                    // `>>`, `2>&1`: the target stays a word, which starts nothing.
                    while matches!(self.peek(0), Some('>' | '&' | '|')) {
                        self.at += 1;
                    }
                }
                '<' => self.redirected_input(),
                '#' if self.word.is_none() => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                _ => {
                    self.push(c);
                    self.at += 1;
                }
            }
        }
        self.end_command();
    }

    fn double_quoted(&mut self) {
        self.word.get_or_insert_default();
        self.at += 1;
        while let Some(c) = self.peek(0) {
            match c {
                '"' => {
                    self.at += 1;
                    return;
                }
                _ if Some(c) == self.escape() => {
                    if let Some(next) = self.peek(1) {
                        self.push(next);
                    }
                    self.at += 2;
                }
                '$' if self.peek(1) == Some('(') => self.substitution(),
                '`' if self.dialect == Dialect::Posix => self.backticks(),
                _ => {
                    self.push(c);
                    self.at += 1;
                }
            }
        }
    }

    /// `$(…)`, up to its closing parenthesis.
    fn substitution(&mut self) {
        self.at += 2;
        let mut inside = String::new();
        let mut open = 1;
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '(' => open += 1,
                ')' => open -= 1,
                _ => {}
            }
            if open == 0 {
                break;
            }
            inside.push(c);
        }
        self.nested.push(inside);
        self.push('_');
    }

    fn backticks(&mut self) {
        self.at += 1;
        let mut inside = String::new();
        while let Some(c) = self.peek(0) {
            self.at += 1;
            if c == '`' {
                break;
            }
            inside.push(c);
        }
        self.nested.push(inside);
        self.push('_');
    }

    /// `@'` to `'@` alone at the start of a line (PowerShell).
    fn here_string(&mut self, quote: char) {
        self.at += 2;
        let mut text = String::new();
        while let Some(c) = self.peek(0) {
            if c == '\n' && self.peek(1) == Some(quote) && self.peek(2) == Some('@') {
                self.at += 3;
                break;
            }
            text.push(c);
            self.at += 1;
        }
        self.word = Some(text);
    }

    /// `< file`, `<<< text`, or `<<END`, whose body is on the next lines.
    fn redirected_input(&mut self) {
        self.end_word();
        let signs = (0..3).take_while(|i| self.peek(*i) == Some('<')).count();
        self.at += signs;
        if signs != 2 {
            return;
        }
        if self.peek(0) == Some('-') {
            self.at += 1;
        }
        while self.peek(0) == Some(' ') {
            self.at += 1;
        }
        let mut end = String::new();
        while let Some(c) = self
            .peek(0)
            .filter(|c| !c.is_whitespace() && !";|&<>()".contains(*c))
        {
            if !matches!(c, '\'' | '"' | '\\') {
                end.push(c);
            }
            self.at += 1;
        }
        if !end.is_empty() {
            self.heredocs.push(end);
        }
    }

    fn skip_heredocs(&mut self) {
        for end in std::mem::take(&mut self.heredocs) {
            while self.peek(0).is_some() {
                let line: String = self.chars[self.at..]
                    .iter()
                    .take_while(|c| **c != '\n')
                    .collect();
                self.at += line.chars().count() + 1;
                if line.trim() == end {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use honeypot_config::model::PermissionMode;
    use serde_json::json;

    use super::*;

    fn bash(line: &str) -> bool {
        !started_agents("Bash", &json!({ "command": line })).is_empty()
    }

    fn powershell(line: &str) -> bool {
        !started_agents("PowerShell", &json!({ "command": line })).is_empty()
    }

    #[test]
    fn the_ways_to_start_an_agent_are_seen() {
        for line in [
            r#"codex exec "review this""#,
            "codex -m gpt-6 -C /repo exec 'review this'",
            "codex review --base main",
            "claude -p 'review this' > out.md",
            "cat task.md | claude --print",
            "opencode run 'review this'",
            "gemini -p hello",
            "cd /repo && codex exec - < task.md",
            "FOO=1 timeout 600 codex exec x",
            "nohup codex exec x > log 2>&1 &",
            "npx -y @openai/codex@latest exec x",
            "pnpm dlx @anthropic-ai/claude-code -p x",
            "bash -lc \"cd /repo; codex exec 'x'\"",
            "answer=$(codex exec x)",
            "echo \"$(claude -p x)\"",
            "if true; then codex exec x; fi",
            "/c/tools/codex.exe exec x",
            "codex exec - <<'END'\nreview this\nEND",
            "codex \\\n  exec x",
            "orca orchestration worker-start --agent codex --model gpt-6.3-astra",
            "\"$ORCA\" orchestration dispatch --task t1",
            "orca worktree create --name a --agent=codex",
            "orca terminal create --command 'claude --model opus'",
        ] {
            assert!(bash(line), "{line}");
        }
        for line in [
            "$answer = codex exec 'x'",
            "& 'C:\\tools\\codex.cmd' exec x",
            "Start-Process codex -ArgumentList 'exec', 'review'",
            "$env:A='1'; claude -p x",
            "1..3 | ForEach-Object { codex exec $_ }",
            "cmd /c codex exec x",
        ] {
            assert!(powershell(line), "{line}");
        }
        let argv = json!({"command": ["bash", "-lc", "codex exec x"]});
        assert_eq!(started_agents("shell", &argv), ["codex exec x"]);
    }

    #[test]
    fn what_starts_no_agent_is_left_alone() {
        for line in [
            "codex --version",
            "codex exec --help",
            "claude mcp list",
            "opencode models",
            "orca status --json",
            "orca orchestration worker-show ctx_1",
            "orca terminal create --command 'npm run dev'",
            "git commit -m 'Explain codex exec and claude -p'",
            "git commit -F - <<'END'\ncodex exec x\nEND\ngit status",
            "echo hello # codex exec x",
            "grep -rn 'claude -p' docs",
            "rg codex exec",
            "mkdir -p codex/exec",
            "cat docs/codex.md; ls claude",
            "$TOOL run",
            "cp -p claude /tmp",
        ] {
            assert!(!bash(line), "{line}");
        }
        assert!(!powershell("git commit -m @'\ncodex exec 'x'\n'@"));
        assert!(started_agents("Read", &json!({"file_path": "codex exec"})).is_empty());
        // Nothing that breaks the reading.
        for line in ["'", "\"$(", "`", "<<", "codex", "\\", "@'", "$(", ""] {
            let _ = (bash(line), powershell(line));
        }
    }

    #[test]
    fn only_a_pattern_that_names_the_command_allows_it() {
        let starts = |rule: Option<PermissionRule>, line: &str| {
            let policy = PermissionPolicy {
                run_commands: rule,
                ..PermissionPolicy::default()
            };
            starts_unnamed_agent(&policy, "Bash", &json!({ "command": line }))
        };
        let patterns = |p: &[&str]| {
            Some(PermissionRule::Patterns(
                p.iter().map(|p| (*p).to_owned()).collect(),
            ))
        };
        let line = "cd /repo && codex exec x";
        assert!(starts(None, line));
        assert!(starts(
            Some(PermissionRule::Mode(PermissionMode::Allow)),
            line
        ));
        assert!(starts(patterns(&["cargo *"]), line));
        assert!(!starts(patterns(&["codex exec *"]), line));
        assert!(!starts(patterns(&["*"]), line));
        assert!(!starts(patterns(&[line]), line));
        assert!(starts(
            patterns(&["codex exec *"]),
            "codex exec x; claude -p y"
        ));
        assert!(!starts(None, "cargo test"));
    }
}
