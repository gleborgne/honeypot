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
//! Two policies open more than their rules say:
//! - `run_commands: allow` also lets the read-only tools read outside the workspace: a
//!   command could read the same file;
//! - **full access** (the five categories on `allow`) never asks, not even for a tool the
//!   policy cannot categorize.
//!
//! Permissions are a guard rail against honest mistakes, not a sandbox (§5): the
//! categorization is heuristic (tool names of Claude Code, a `command` field…).

pub mod access;
pub mod commands;
mod contained;
pub mod folders;
pub mod launches;
pub mod learning;
pub mod read_only;
pub mod risks;

use std::path::{Component, Path, PathBuf};

use honeypot_config::model::{PermissionMode, PermissionPolicy, PermissionRule, WORKSPACE_PATTERN};
use honeypot_core::FOLDER_GRANT;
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
/// A file an agent takes away with a tool of its own (Codex): no command says so.
const DELETE_TOOL: &str = "Delete";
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

/// `(git push, delete)` found in a command line, whatever the way it is written ([`risks`]). The
/// raw text of a line the splitter cannot read is searched too.
fn command_effects(command: &str, dialect: Dialect) -> (bool, bool) {
    let risks = risks::of_line(command, dialect);
    let raw = commands::split(command, dialect).is_err();
    (
        risks.push || (raw && command.contains("git push")),
        risks.delete || (raw && is_delete_command_raw(command)),
    )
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
    if EDIT_TOOLS.contains(&tool) || tool == FOLDER_GRANT {
        let path = PATH_FIELDS.iter().find_map(|f| str_field(input, f));
        touches.push(Touch {
            category: Category::EditFiles,
            subject: path.map(str::to_owned),
        });
    } else if tool == DELETE_TOOL {
        // Without a path, all it says: remembered, it never covers another delete.
        let path = PATH_FIELDS.iter().find_map(|f| str_field(input, f));
        touches.push(Touch {
            category: Category::DeleteFiles,
            subject: Some(path.map_or_else(|| input.to_string(), str::to_owned)),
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
    // Some agents read `~/a` as a file of the home folder, and `file:///a` as `/a`.
    if let Some(Component::Normal(name)) = path.components().next() {
        let name = name.to_string_lossy();
        if name.starts_with('~') || name.eq_ignore_ascii_case("file:") {
            return false;
        }
    }
    // On Windows `/etc/a` and `C:a` are "relative" too, but not to the working directory.
    let rooted = path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_)));
    if !rooted {
        return true;
    }
    roots.iter().any(|root| within(path, root))
}

/// `path` with the short names of Windows (`C:\Users\LONGNA~1`) written in full, as far as it
/// exists. The folder of temporary files is often given that way.
fn long_names(path: &Path) -> std::borrow::Cow<'_, Path> {
    if !path.to_string_lossy().contains('~') {
        return path.into();
    }
    for known in path.ancestors() {
        let Ok(full) = known.canonicalize() else {
            continue;
        };
        // `canonicalize` answers with the `\\?\` form.
        let text = full.to_string_lossy();
        let full = Path::new(text.strip_prefix(r"\\?\").unwrap_or(&text));
        let rest = path.strip_prefix(known).unwrap_or(Path::new(""));
        return full.join(rest).into();
    }
    path.into()
}

/// True when absolute `path` is `root` or below it. Case-insensitive on Windows,
/// where `C:/a` and `c:\A` name the same folder, and so do a long name and its short form.
fn within(path: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        let lower = |p: &Path| -> Vec<String> {
            long_names(p)
                .components()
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

/// Verdict of a read-only tool: allowed when what it reads is in the workspace, the
/// artifacts folder or a folder `policy` opens for editing (no path: the working directory).
fn judge_read(
    policy: &PermissionPolicy,
    tool: &str,
    input: &Value,
    dirs: &Dirs<'_>,
) -> PolicyVerdict {
    let mut readable: Vec<PathBuf> = dirs
        .workspace
        .iter()
        .chain(dirs.artifacts)
        .cloned()
        .collect();
    readable.extend(folders::opened(policy));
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
    // The very line of a pattern was approved by a human ("allow always" may learn a
    // whole line): it matches as written, whether or not it can be split.
    if patterns.iter().any(|p| p == command) {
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
            let matches = if touch.category == Category::EditFiles {
                folders::covers
            } else {
                glob_match
            };
            let matched = touch
                .subject
                .as_deref()
                .is_some_and(|s| patterns.iter().any(|p| matches(p, s)));
            if matched {
                return PolicyVerdict::Allow;
            }
            // The free workspace, kept next to what was learned.
            if !patterns.iter().any(|p| p == WORKSPACE_PATTERN) {
                return PolicyVerdict::Ask;
            }
            PermissionMode::Workspace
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

fn allows(policy: &PermissionPolicy, category: Category) -> bool {
    category.rule(policy) == Some(&PermissionRule::Mode(PermissionMode::Allow))
}

/// Every category is on `allow`: nothing is left to ask.
pub fn is_full_access(policy: &PermissionPolicy) -> bool {
    [
        Category::EditFiles,
        Category::RunCommands,
        Category::Network,
        Category::DeleteFiles,
        Category::GitPush,
    ]
    .into_iter()
    .all(|category| allows(policy, category))
}

/// The request edits a file of the artifacts folder.
fn is_artifact(touch: &Touch, artifacts: &[PathBuf]) -> bool {
    touch.category == Category::EditFiles
        && (touch.subject.as_deref()).is_some_and(|path| inside_absolute(path, artifacts))
}

/// Judges a request against `policy`.
pub fn evaluate(
    policy: &PermissionPolicy,
    tool: &str,
    input: &Value,
    dirs: &Dirs<'_>,
) -> PolicyVerdict {
    if READ_TOOLS.contains(&tool) {
        if allows(policy, Category::RunCommands) {
            return PolicyVerdict::Allow;
        }
        return judge_read(policy, tool, input, dirs);
    }
    let touches = categorize(tool, input);
    if touches.is_empty() {
        if is_full_access(policy) {
            return PolicyVerdict::Allow;
        }
        return PolicyVerdict::Ask;
    }
    let dialect = Dialect::of_tool(tool);
    let verdicts: Vec<PolicyVerdict> = touches
        .iter()
        .map(|t| match t {
            // Artifacts are written through `write_artifact`, never directly.
            _ if is_artifact(t, dirs.artifacts) => PolicyVerdict::Deny,
            _ => judge(t, t.category.rule(policy), dialect, dirs.workspace),
        })
        .collect();
    if verdicts.contains(&PolicyVerdict::Deny) {
        PolicyVerdict::Deny
    } else if verdicts.contains(&PolicyVerdict::Ask)
        // `delete_files` was written for commands: only full access speaks for this tool.
        || (tool == DELETE_TOOL && !is_full_access(policy))
    {
        PolicyVerdict::Ask
    } else {
        PolicyVerdict::Allow
    }
}

/// Whether the request writes in the artifacts folder: always denied, whatever the rules say.
pub fn writes_artifacts(tool: &str, input: &Value, dirs: &Dirs<'_>) -> bool {
    categorize(tool, input)
        .iter()
        .any(|t| is_artifact(t, dirs.artifacts))
}

/// True when every category the request touches has a rule in `learned` that
/// allows it (unset categories do not fall back to the defaults).
pub fn allowed_by(learned: &PermissionPolicy, tool: &str, input: &Value, dirs: &Dirs<'_>) -> bool {
    if READ_TOOLS.contains(&tool) {
        return !folders::opened(learned).is_empty()
            && judge_read(learned, tool, input, dirs) == PolicyVerdict::Allow;
    }
    let touches = categorize(tool, input);
    let dialect = Dialect::of_tool(tool);
    !touches.is_empty()
        && touches.iter().all(|t| {
            !is_artifact(t, dirs.artifacts)
                && t.category.rule(learned).is_some_and(|rule| {
                    judge(t, Some(rule), dialect, dirs.workspace) == PolicyVerdict::Allow
                })
        })
}

/// Rules learned from an "allow always" answer: one per category touched, the
/// exact subject as a pattern (or `allow` when there is no subject). A line that only runs
/// commands is remembered command by command ([`learning`]); a push or a delete is judged on
/// the whole line, and remembered whole.
pub fn learned_rules(tool: &str, input: &Value) -> Vec<(Category, PermissionRule)> {
    let touches = categorize(tool, input);
    let commands_only = touches.len() == 1 && touches[0].category == Category::RunCommands;
    touches
        .into_iter()
        .map(|t| {
            let rule = match t.subject {
                Some(line) if commands_only => PermissionRule::Patterns(
                    learning::learned_commands(&line, Dialect::of_tool(tool)),
                ),
                Some(subject) => PermissionRule::Patterns(vec![subject]),
                None => PermissionRule::Mode(PermissionMode::Allow),
            };
            (t.category, rule)
        })
        .collect()
}

#[cfg(test)]
mod tests;
