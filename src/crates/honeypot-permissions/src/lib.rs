//! Evaluation of an agent's permission policy (spec §5) before a request reaches
//! the human.
//!
//! A tool request is sorted into the policy categories it touches
//! (`edit_files`, `run_commands`, `network`, `delete_files`, `git_push`), each
//! category is judged by its rule, and the verdicts combine with **deny first**,
//! then ask, then allow. A request the policy cannot categorize goes to the human.
//!
//! Two built-in allowances come before the policy rules:
//! - **read-only tools** (`Read`, `Glob`, `Grep`, `LS`, `NotebookRead`) are allowed on
//!   the agent's workspace and on the execution's artifacts folder, which the engine
//!   fills for the agent (`task.md`, the inputs of its step…). Writing in the artifacts
//!   folder is denied: artifacts are written through `write_artifact`;
//! - **read-only shell commands** ([`crate::commands`]) are allowed whenever
//!   `run_commands` is not `deny`. A compound line is split and allowed only when each
//!   of its parts is (by the built-in list or a pattern of the rule).
//!
//! Permissions are a guard rail against honest mistakes, not a sandbox (§5): the
//! categorization is heuristic (tool names of Claude Code, a `command` field…).

pub mod commands;

use std::path::{Component, Path, PathBuf};

use honeypot_config::model::{PermissionMode, PermissionPolicy, PermissionRule};
use serde_json::Value;

use crate::commands::Dialect;

/// The directories a request is judged against.
#[derive(Debug, Clone, Copy, Default)]
pub struct Dirs<'a> {
    /// Directories the agent may freely edit under a `workspace` rule (and read).
    pub workspace: &'a [PathBuf],
    /// Read-only directories: the execution's artifacts folder.
    pub artifacts: &'a [PathBuf],
}

/// A policy category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    EditFiles,
    RunCommands,
    Network,
    DeleteFiles,
    GitPush,
}

impl Category {
    /// Name of the field in the YAML policy.
    pub fn name(self) -> &'static str {
        match self {
            Self::EditFiles => "edit_files",
            Self::RunCommands => "run_commands",
            Self::Network => "network",
            Self::DeleteFiles => "delete_files",
            Self::GitPush => "git_push",
        }
    }

    fn rule(self, policy: &PermissionPolicy) -> Option<&PermissionRule> {
        match self {
            Self::EditFiles => policy.edit_files.as_ref(),
            Self::RunCommands => policy.run_commands.as_ref(),
            Self::Network => policy.network.as_ref(),
            Self::DeleteFiles => policy.delete_files.as_ref(),
            Self::GitPush => policy.git_push.as_ref(),
        }
    }

    /// Spec §5 default: free edits inside the workspace, ask for the rest.
    fn default_mode(self) -> PermissionMode {
        match self {
            Self::EditFiles => PermissionMode::Workspace,
            _ => PermissionMode::Ask,
        }
    }

    /// A policy with only this category set to `rule`.
    pub fn policy_with(self, rule: PermissionRule) -> PermissionPolicy {
        let mut policy = PermissionPolicy::default();
        let field = match self {
            Self::EditFiles => &mut policy.edit_files,
            Self::RunCommands => &mut policy.run_commands,
            Self::Network => &mut policy.network,
            Self::DeleteFiles => &mut policy.delete_files,
            Self::GitPush => &mut policy.git_push,
        };
        *field = Some(rule);
        policy
    }
}

/// Outcome of the policy for one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyVerdict {
    Allow,
    Deny,
    /// Not covered: the human decides.
    Ask,
}

/// One category touched by a request, with what it is about (a path, a command,
/// a URL), matched against pattern rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touch {
    pub category: Category,
    pub subject: Option<String>,
}

const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];
const NETWORK_TOOLS: &[&str] = &["WebFetch", "WebSearch"];
/// Tools that only read files (Claude Code names).
const READ_TOOLS: &[&str] = &["Read", "Glob", "Grep", "LS", "NotebookRead"];
const PATH_FIELDS: &[&str] = &["file_path", "path", "notebook_path"];
/// Shells whose `-c`-like argument holds the command line (argv form of Codex).
const SHELLS: &[&str] = &[
    "bash",
    "sh",
    "zsh",
    "pwsh",
    "powershell",
    "powershell.exe",
    "pwsh.exe",
    "cmd",
    "cmd.exe",
];
const SHELL_FLAGS: &[&str] = &["-c", "-lc", "-Command", "-command", "/C", "/c"];

fn str_field<'a>(input: &'a Value, field: &str) -> Option<&'a str> {
    input.get(field).and_then(Value::as_str)
}

const DELETE_COMMANDS: &[&str] = &[
    "rm",
    "rmdir",
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
    "unlink",
];

/// Raw heuristic, for lines the splitter cannot read.
fn is_delete_command_raw(command: &str) -> bool {
    command.split(['&', '|', ';', '\n']).any(|part| {
        let mut words = part.split_whitespace();
        words
            .next()
            .is_some_and(|w| DELETE_COMMANDS.contains(&w.to_ascii_lowercase().as_str()))
            || part.contains("git rm ")
    })
}

/// The `git` sub-command of a simple command, global options skipped.
fn git_subcommand(part: &[String]) -> Option<&str> {
    if part.first().map(String::as_str) != Some("git") {
        return None;
    }
    let mut i = 1;
    while let Some(word) = part.get(i) {
        match word.as_str() {
            "-C" | "-c" => i += 2,
            w if w.starts_with('-') => i += 1,
            w => return Some(w),
        }
    }
    None
}

/// `(git push, delete)` found in a command line. Split into parts when possible (so
/// quoted text does not count), else the raw text is searched.
fn command_effects(command: &str, dialect: Dialect) -> (bool, bool) {
    match commands::split(command, dialect) {
        Ok(parts) => (
            parts.iter().any(|p| git_subcommand(p) == Some("push")),
            parts.iter().any(|p| {
                DELETE_COMMANDS.contains(&p[0].to_ascii_lowercase().as_str())
                    || git_subcommand(p) == Some("rm")
            }),
        ),
        Err(_) => (command.contains("git push"), is_delete_command_raw(command)),
    }
}

/// The command line of a shell tool call: a `command` string (Claude's `Bash` and
/// `PowerShell`), or an argv array (Codex): `[shell, -c, line]` gives `line`, plain
/// words are joined when none needs quoting.
fn command_text(input: &Value) -> Option<String> {
    match input.get("command")? {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let argv: Vec<&str> = items.iter().map(Value::as_str).collect::<Option<_>>()?;
            match argv.as_slice() {
                [shell, flag, line] if is_shell(shell) && SHELL_FLAGS.contains(flag) => {
                    Some((*line).to_owned())
                }
                [] => None,
                words
                    if words.iter().all(|w| {
                        !w.is_empty()
                            && w.chars()
                                .all(|c| c.is_ascii_alphanumeric() || "-_./:=,@+%".contains(c))
                    }) =>
                {
                    Some(words.join(" "))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_shell(program: &str) -> bool {
    let name = Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(program)
        .to_ascii_lowercase();
    SHELLS.contains(&name.as_str())
}

/// The categories `tool` called with `input` touches. Empty: unknown tool.
pub fn categorize(tool: &str, input: &Value) -> Vec<Touch> {
    let mut touches = Vec::new();
    if EDIT_TOOLS.contains(&tool) {
        let path = PATH_FIELDS.iter().find_map(|f| str_field(input, f));
        touches.push(Touch {
            category: Category::EditFiles,
            subject: path.map(str::to_owned),
        });
    } else if NETWORK_TOOLS.contains(&tool) {
        let target = str_field(input, "url").or_else(|| str_field(input, "query"));
        touches.push(Touch {
            category: Category::Network,
            subject: target.map(str::to_owned),
        });
    } else if let Some(command) = command_text(input) {
        let command = command.as_str();
        let subject = Some(command.trim().to_owned());
        touches.push(Touch {
            category: Category::RunCommands,
            subject: subject.clone(),
        });
        let (push, delete) = command_effects(command, Dialect::of_tool(tool));
        if push {
            touches.push(Touch {
                category: Category::GitPush,
                subject: subject.clone(),
            });
        }
        if delete {
            touches.push(Touch {
                category: Category::DeleteFiles,
                subject,
            });
        }
    }
    touches
}

/// `*` matches any run of characters (including none); everything else is literal.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    let Some(after) = rest.strip_prefix(first) else {
        return false;
    };
    rest = after;
    for middle in &parts[1..parts.len() - 1] {
        match rest.find(middle) {
            Some(i) => rest = &rest[i + middle.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

/// True when `path` (absolute, or relative to the working directory) stays in
/// one of `roots`. Paths climbing with `..` never count as inside.
fn inside(path: &str, roots: &[PathBuf]) -> bool {
    let path = Path::new(path);
    if path.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    if path.is_relative() {
        return true;
    }
    roots.iter().any(|root| within(path, root))
}

/// True when absolute `path` is `root` or below it. Case-insensitive on Windows,
/// where `C:/a` and `c:\A` name the same folder.
fn within(path: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        let lower = |p: &Path| -> Vec<String> {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                .collect()
        };
        let (path, root) = (lower(path), lower(root));
        path.len() >= root.len() && path[..root.len()] == root[..]
    } else {
        path.starts_with(root)
    }
}

/// True when absolute `path` is in one of `roots` (relative paths never are).
fn inside_absolute(path: &str, roots: &[PathBuf]) -> bool {
    Path::new(path).is_absolute() && inside(path, roots)
}

/// Verdict of a read-only tool: allowed when what it reads is in the workspace or
/// the artifacts folder (no path: the working directory).
fn judge_read(tool: &str, input: &Value, dirs: &Dirs<'_>) -> PolicyVerdict {
    let readable: Vec<PathBuf> = dirs
        .workspace
        .iter()
        .chain(dirs.artifacts)
        .cloned()
        .collect();
    let path = PATH_FIELDS.iter().find_map(|f| str_field(input, f));
    let path_ok = match path {
        Some(path) => inside(path, &readable),
        // `Read` always names its file; the others default to the working directory.
        None => tool != "Read" && tool != "NotebookRead",
    };
    // An absolute `Glob` pattern names its own folder: the part before the first
    // wildcard must be readable too.
    let pattern_ok = match (tool, str_field(input, "pattern")) {
        ("Glob", Some(pattern)) => {
            let fixed = pattern
                .find(['*', '?', '[', '{'])
                .map_or(pattern, |i| &pattern[..i]);
            inside(fixed, &readable)
        }
        _ => true,
    };
    if path_ok && pattern_ok {
        PolicyVerdict::Allow
    } else {
        PolicyVerdict::Ask
    }
}

/// Verdict of a shell command line under the `run_commands` rule.
fn judge_command(rule: Option<&PermissionRule>, command: &str, dialect: Dialect) -> PolicyVerdict {
    let patterns: &[String] = match rule {
        Some(PermissionRule::Mode(PermissionMode::Deny)) => return PolicyVerdict::Deny,
        Some(PermissionRule::Mode(PermissionMode::Allow)) => return PolicyVerdict::Allow,
        Some(PermissionRule::Patterns(patterns)) => patterns,
        _ => &[],
    };
    // A pattern without wildcard is an exact line approved by a human ("allow
    // always" learns the exact subject): it matches the whole line as written.
    if patterns.iter().any(|p| !p.contains('*') && p == command) {
        return PolicyVerdict::Allow;
    }
    // Lines the splitter cannot read safely fall back to asking.
    let Ok(parts) = commands::split(command, dialect) else {
        return PolicyVerdict::Ask;
    };
    let allowed = |part: &Vec<String>| {
        commands::is_read_only(part) || {
            let text = part.join(" ");
            patterns.iter().any(|p| glob_match(p, &text))
        }
    };
    if !parts.is_empty() && parts.iter().all(allowed) {
        PolicyVerdict::Allow
    } else {
        PolicyVerdict::Ask
    }
}

fn judge(
    touch: &Touch,
    rule: Option<&PermissionRule>,
    dialect: Dialect,
    workspace: &[PathBuf],
) -> PolicyVerdict {
    if let (Category::RunCommands, Some(command)) = (touch.category, touch.subject.as_deref()) {
        return judge_command(rule, command, dialect);
    }
    let mode = match rule {
        Some(PermissionRule::Patterns(patterns)) => {
            let matched = touch
                .subject
                .as_deref()
                .is_some_and(|s| patterns.iter().any(|p| glob_match(p, s)));
            return if matched {
                PolicyVerdict::Allow
            } else {
                PolicyVerdict::Ask
            };
        }
        Some(PermissionRule::Mode(mode)) => *mode,
        None => touch.category.default_mode(),
    };
    match mode {
        PermissionMode::Allow => PolicyVerdict::Allow,
        PermissionMode::Deny => PolicyVerdict::Deny,
        PermissionMode::Ask => PolicyVerdict::Ask,
        PermissionMode::Workspace => match (touch.category, touch.subject.as_deref()) {
            (Category::EditFiles | Category::DeleteFiles, Some(path))
                if inside(path, workspace) =>
            {
                PolicyVerdict::Allow
            }
            _ => PolicyVerdict::Ask,
        },
    }
}

/// Judges a request against `policy`.
pub fn evaluate(
    policy: &PermissionPolicy,
    tool: &str,
    input: &Value,
    dirs: &Dirs<'_>,
) -> PolicyVerdict {
    if READ_TOOLS.contains(&tool) {
        return judge_read(tool, input, dirs);
    }
    let touches = categorize(tool, input);
    if touches.is_empty() {
        return PolicyVerdict::Ask;
    }
    let dialect = Dialect::of_tool(tool);
    let verdicts: Vec<PolicyVerdict> = touches
        .iter()
        .map(|t| match (t.category, t.subject.as_deref()) {
            // Artifacts are written through `write_artifact`, never directly.
            (Category::EditFiles, Some(path)) if inside_absolute(path, dirs.artifacts) => {
                PolicyVerdict::Deny
            }
            _ => judge(t, t.category.rule(policy), dialect, dirs.workspace),
        })
        .collect();
    if verdicts.contains(&PolicyVerdict::Deny) {
        PolicyVerdict::Deny
    } else if verdicts.contains(&PolicyVerdict::Ask) {
        PolicyVerdict::Ask
    } else {
        PolicyVerdict::Allow
    }
}

/// True when every category the request touches has a rule in `learned` that
/// allows it (unset categories do not fall back to the defaults).
pub fn allowed_by(learned: &PermissionPolicy, tool: &str, input: &Value, dirs: &Dirs<'_>) -> bool {
    let touches = categorize(tool, input);
    let dialect = Dialect::of_tool(tool);
    !touches.is_empty()
        && touches.iter().all(|t| {
            let in_artifacts = t.category == Category::EditFiles
                && t.subject
                    .as_deref()
                    .is_some_and(|p| inside_absolute(p, dirs.artifacts));
            !in_artifacts
                && t.category.rule(learned).is_some_and(|rule| {
                    judge(t, Some(rule), dialect, dirs.workspace) == PolicyVerdict::Allow
                })
        })
}

/// Rules learned from an "allow always" answer: one per category touched, the
/// exact subject as a pattern (or `allow` when there is no subject).
pub fn learned_rules(tool: &str, input: &Value) -> Vec<(Category, PermissionRule)> {
    categorize(tool, input)
        .into_iter()
        .map(|t| {
            let rule = match t.subject {
                Some(subject) => PermissionRule::Patterns(vec![subject]),
                None => PermissionRule::Mode(PermissionMode::Allow),
            };
            (t.category, rule)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ws() -> Vec<PathBuf> {
        vec![std::env::temp_dir().join("ws")]
    }

    fn dirs(workspace: &[PathBuf]) -> Dirs<'_> {
        Dirs {
            workspace,
            artifacts: &[],
        }
    }

    #[test]
    fn default_policy_allows_workspace_edits_and_asks_for_commands() {
        let policy = PermissionPolicy::default();
        let inside = ws()[0].join("src/a.rs");
        let input = json!({"file_path": inside.to_string_lossy()});
        assert_eq!(
            evaluate(&policy, "Edit", &input, &dirs(&ws())),
            PolicyVerdict::Allow
        );
        let outside = std::env::temp_dir().join("elsewhere/a.rs");
        let input = json!({"file_path": outside.to_string_lossy()});
        assert_eq!(
            evaluate(&policy, "Edit", &input, &dirs(&ws())),
            PolicyVerdict::Ask
        );
        let input = json!({"file_path": "../escape.rs"});
        assert_eq!(
            evaluate(&policy, "Write", &input, &dirs(&ws())),
            PolicyVerdict::Ask
        );
        let input = json!({"command": "cargo test"});
        assert_eq!(
            evaluate(&policy, "Bash", &input, &dirs(&ws())),
            PolicyVerdict::Ask
        );
        assert_eq!(
            evaluate(&policy, "mystery", &json!({}), &dirs(&ws())),
            PolicyVerdict::Ask
        );
        // The tools of an agent's own MCP servers are never pre-approved.
        let allow_all = PermissionPolicy {
            edit_files: Some(PermissionRule::Mode(PermissionMode::Allow)),
            run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
            network: Some(PermissionRule::Mode(PermissionMode::Allow)),
            ..PermissionPolicy::default()
        };
        for policy in [&policy, &allow_all] {
            assert_eq!(
                evaluate(
                    policy,
                    "mcp__github__create_issue",
                    &json!({"title": "x"}),
                    &dirs(&ws())
                ),
                PolicyVerdict::Ask
            );
        }
    }

    #[test]
    fn patterns_allow_and_deny_wins() {
        let policy = PermissionPolicy {
            run_commands: Some(PermissionRule::Patterns(vec!["cargo *".into()])),
            git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
            ..Default::default()
        };
        let run = |c: &str| evaluate(&policy, "Bash", &json!({"command": c}), &dirs(&ws()));
        assert_eq!(run("cargo test --workspace"), PolicyVerdict::Allow);
        assert_eq!(run("npm test"), PolicyVerdict::Ask);
        let allow_all = PermissionPolicy {
            run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
            ..policy.clone()
        };
        let push = json!({"command": "git push origin main"});
        assert_eq!(
            evaluate(&allow_all, "Bash", &push, &dirs(&ws())),
            PolicyVerdict::Deny
        );
        let rm = json!({"command": "rm -rf target"});
        assert_eq!(
            evaluate(&allow_all, "Bash", &rm, &dirs(&ws())),
            PolicyVerdict::Ask
        );
    }

    #[test]
    fn learned_rules_use_the_exact_subject() {
        let learned = learned_rules("Bash", &json!({"command": "npm test"}));
        assert_eq!(
            learned,
            vec![(
                Category::RunCommands,
                PermissionRule::Patterns(vec!["npm test".into()])
            )]
        );
        assert!(learned_rules("mystery", &json!({})).is_empty());
    }

    #[test]
    fn glob() {
        assert!(glob_match("cargo *", "cargo test"));
        assert!(glob_match("*.rs", "src/a.rs"));
        assert!(glob_match("a*b*c", "abxbc"));
        assert!(!glob_match("a*b", "ac"));
        assert!(glob_match("exact", "exact"));
        assert!(!glob_match("exact", "exactly"));
    }

    fn dev_policy() -> PermissionPolicy {
        PermissionPolicy {
            edit_files: Some(PermissionRule::Mode(PermissionMode::Workspace)),
            run_commands: Some(PermissionRule::Patterns(vec![
                "cargo *".into(),
                "git status*".into(),
                "git diff*".into(),
                "git log*".into(),
                "git show*".into(),
            ])),
            git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
            ..Default::default()
        }
    }

    fn bash(policy: &PermissionPolicy, line: &str) -> PolicyVerdict {
        evaluate(policy, "Bash", &json!({"command": line}), &dirs(&ws()))
    }

    #[test]
    fn compound_commands_split_into_allowed_parts() {
        let policy = dev_policy();
        // The line that blocked the first real run for an hour.
        assert_eq!(
            bash(
                &policy,
                "cd src && ls crates 2>/dev/null; ls; git ls-files | grep -i cli"
            ),
            PolicyVerdict::Allow
        );
        assert_eq!(
            bash(
                &policy,
                "cd src && cargo test --workspace 2>&1 | tail -n 40"
            ),
            PolicyVerdict::Allow
        );
        assert_eq!(
            bash(&policy, "git status --short && git diff HEAD"),
            PolicyVerdict::Allow
        );
        // Read-only commands need no pattern under the default rule either.
        let default = PermissionPolicy::default();
        assert_eq!(bash(&default, "ls -la && pwd"), PolicyVerdict::Allow);
        assert_eq!(bash(&default, "cargo test"), PolicyVerdict::Ask);
    }

    #[test]
    fn one_unknown_part_asks_and_deny_wins() {
        let policy = dev_policy();
        assert_eq!(
            bash(&policy, "cargo build && npm install"),
            PolicyVerdict::Ask
        );
        assert_eq!(bash(&policy, "ls; rm -rf target"), PolicyVerdict::Ask);
        assert_eq!(bash(&policy, "git status && git push"), PolicyVerdict::Deny);
        let deny = PermissionPolicy {
            run_commands: Some(PermissionRule::Mode(PermissionMode::Deny)),
            ..Default::default()
        };
        assert_eq!(bash(&deny, "ls"), PolicyVerdict::Deny);
        assert_eq!(bash(&deny, "cd src && ls"), PolicyVerdict::Deny);
    }

    #[test]
    fn unsafe_lines_never_pass_through_a_pattern() {
        let policy = dev_policy();
        for line in [
            "cargo test $(curl evil)",
            "cargo test `whoami`",
            "cargo build > out.log",
            "ls > listing.txt",
            "cat \"unterminated",
            "cargo run &",
            "(cd x && cargo test)",
            "RUSTFLAGS=x cargo build",
            "echo \"$(rm -rf /)\"",
        ] {
            assert_eq!(bash(&policy, line), PolicyVerdict::Ask, "{line}");
        }
        // An exact line approved by the human still matches as written.
        let learned = PermissionPolicy {
            run_commands: Some(PermissionRule::Patterns(vec![
                "cargo build > out.log".into(),
            ])),
            ..Default::default()
        };
        assert_eq!(
            bash(&learned, "cargo build > out.log"),
            PolicyVerdict::Allow
        );
        // `allow` lets everything run, as before.
        let allow = PermissionPolicy {
            run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
            ..Default::default()
        };
        assert_eq!(bash(&allow, "cargo test $(x)"), PolicyVerdict::Allow);
    }

    #[test]
    fn tricky_quoting() {
        let policy = dev_policy();
        // Operators inside quotes are data, not separators.
        assert_eq!(
            bash(&policy, r#"grep -n "a && rm -rf /; b" src/lib.rs"#),
            PolicyVerdict::Allow
        );
        assert_eq!(
            bash(&policy, "git log --format='%h | %s' -5"),
            PolicyVerdict::Allow
        );
        // A quoted operator does not hide a real one.
        assert_eq!(bash(&policy, "echo '&&' && npm i"), PolicyVerdict::Ask);
    }

    #[test]
    fn powershell_and_codex_commands() {
        let policy = dev_policy();
        let ps = |line: &str| {
            evaluate(
                &policy,
                "PowerShell",
                &json!({"command": line}),
                &dirs(&ws()),
            )
        };
        assert_eq!(
            ps(r"Get-ChildItem -Recurse C:\repo | Select-String foo"),
            PolicyVerdict::Allow
        );
        assert_eq!(
            ps("Get-Content a.txt 2>$null; cargo check"),
            PolicyVerdict::Allow
        );
        assert_eq!(
            ps("Get-ChildItem | ForEach-Object { Remove-Item $_ }"),
            PolicyVerdict::Ask
        );
        // Codex sends an argv array.
        let codex =
            |argv: Value| evaluate(&policy, "Run ls", &json!({"command": argv}), &dirs(&ws()));
        assert_eq!(
            codex(json!(["bash", "-lc", "ls && git status"])),
            PolicyVerdict::Allow
        );
        assert_eq!(codex(json!(["ls", "-la"])), PolicyVerdict::Allow);
        assert_eq!(codex(json!(["npm", "install"])), PolicyVerdict::Ask);
        assert_eq!(codex(json!(["echo", "a b"])), PolicyVerdict::Ask);
        assert_eq!(
            codex(json!(["/bin/bash", "-c", "git push"])),
            PolicyVerdict::Deny
        );
    }

    #[test]
    fn read_tools_on_workspace_and_artifacts() {
        let root = std::env::temp_dir();
        let workspace = vec![root.join("ws")];
        let artifacts = vec![root.join("data").join("artifacts")];
        let d = Dirs {
            workspace: &workspace,
            artifacts: &artifacts,
        };
        let policy = dev_policy();
        let plan = artifacts[0].join("plan.md");
        let plan = plan.to_string_lossy();
        let read = |tool: &str, input: Value| evaluate(&policy, tool, &input, &d);
        assert_eq!(
            read("Read", json!({"file_path": plan})),
            PolicyVerdict::Allow
        );
        let src = workspace[0].join("src/lib.rs");
        assert_eq!(
            read("Read", json!({"file_path": src.to_string_lossy()})),
            PolicyVerdict::Allow
        );
        assert_eq!(
            read("Grep", json!({"pattern": "fn main"})),
            PolicyVerdict::Allow
        );
        assert_eq!(
            read(
                "Glob",
                json!({"pattern": "**/*.md", "path": artifacts[0].to_string_lossy()})
            ),
            PolicyVerdict::Allow
        );
        let elsewhere = root.join("secrets").join("key.pem");
        assert_eq!(
            read("Read", json!({"file_path": elsewhere.to_string_lossy()})),
            PolicyVerdict::Ask
        );
        let outside_glob = format!("{}/*.pem", root.join("secrets").to_string_lossy());
        assert_eq!(
            read("Glob", json!({"pattern": outside_glob})),
            PolicyVerdict::Ask
        );
        assert_eq!(
            read("Read", json!({"file_path": "../x"})),
            PolicyVerdict::Ask
        );
        assert_eq!(read("Read", json!({})), PolicyVerdict::Ask);
        // Writing in the artifacts folder is denied, even with `edit_files: allow`.
        let allow_edits = PermissionPolicy {
            edit_files: Some(PermissionRule::Mode(PermissionMode::Allow)),
            ..Default::default()
        };
        assert_eq!(
            evaluate(&allow_edits, "Write", &json!({"file_path": plan}), &d),
            PolicyVerdict::Deny
        );
        assert!(!allowed_by(
            &allow_edits,
            "Write",
            &json!({"file_path": plan}),
            &d
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_compare_without_case_or_separator_differences() {
        let workspace = vec![PathBuf::from(r"C:\Users\Me\ws")];
        let d = dirs(&workspace);
        let policy = PermissionPolicy::default();
        let input = json!({"file_path": "c:/users/me/WS/src/a.rs"});
        assert_eq!(evaluate(&policy, "Read", &input, &d), PolicyVerdict::Allow);
        assert_eq!(evaluate(&policy, "Edit", &input, &d), PolicyVerdict::Allow);
        let input = json!({"file_path": r"C:\Users\Me\wsx\a.rs"});
        assert_eq!(evaluate(&policy, "Read", &input, &d), PolicyVerdict::Ask);
    }
}
