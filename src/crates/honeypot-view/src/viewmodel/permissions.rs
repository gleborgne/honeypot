//! Permissions: what a request is about, and what a permission profile allows.

use honeypot_client::*;

use super::{slashed, tool_path};

/// A permission category of the policy (spec §5), as the engine sorts tool calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionCategory {
    EditFiles,
    RunCommands,
    Network,
    DeleteFiles,
    GitPush,
}

impl PermissionCategory {
    /// Field of the YAML policy.
    pub fn name(self) -> &'static str {
        match self {
            Self::EditFiles => "edit_files",
            Self::RunCommands => "run_commands",
            Self::Network => "network",
            Self::DeleteFiles => "delete_files",
            Self::GitPush => "git_push",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::EditFiles => "ui.permission.category.edit_files",
            Self::RunCommands => "ui.permission.category.run_commands",
            Self::Network => "ui.permission.category.network",
            Self::DeleteFiles => "ui.permission.category.delete_files",
            Self::GitPush => "ui.permission.category.git_push",
        }
    }

    /// Deleting files and pushing cannot be undone by a checkpoint.
    pub fn irreversible(self) -> bool {
        matches!(self, Self::DeleteFiles | Self::GitPush)
    }
}

/// What a permission request is about, derived only from the tool call the service sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PermissionFacts {
    pub categories: Vec<PermissionCategory>,
    /// The exact command, file or URL.
    pub target: Option<String>,
    /// The folder the agent works in, when known.
    pub workdir: Option<String>,
    /// The file lies outside the working folder.
    pub outside: bool,
    /// A delete or a push: a checkpoint cannot undo it.
    pub irreversible: bool,
    /// The rules "Always" writes to the policy, one per category (`run_commands: ["npm test"]`).
    pub rules: Vec<String>,
}

const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];
const NETWORK_TOOLS: &[&str] = &["WebFetch", "WebSearch"];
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

/// The command line of a shell tool call, read like the engine does: a `command` string, or an
/// argv array (`[shell, -c, line]`, or plain words).
fn command_line(input: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    match input.get("command")? {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let argv: Vec<&str> = items.iter().map(Value::as_str).collect::<Option<_>>()?;
            match argv.as_slice() {
                [shell, flag, line]
                    if SHELLS.contains(
                        &shell
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or(shell)
                            .to_ascii_lowercase()
                            .as_str(),
                    ) && SHELL_FLAGS.contains(flag) =>
                {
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

/// `(git push, delete)` in a command line, one simple command at a time.
fn command_effects(command: &str) -> (bool, bool) {
    let parts = command.split(['&', '|', ';', '\n']);
    let mut push = false;
    let mut delete = false;
    for part in parts {
        let words: Vec<&str> = part.split_whitespace().collect();
        let Some(first) = words.first() else { continue };
        if DELETE_COMMANDS.contains(&first.to_ascii_lowercase().as_str()) {
            delete = true;
        }
        if *first == "git" {
            // The sub-command, global options skipped.
            let mut i = 1;
            while let Some(word) = words.get(i) {
                match *word {
                    "-C" | "-c" => i += 2,
                    w if w.starts_with('-') => i += 1,
                    "push" => {
                        push = true;
                        break;
                    }
                    "rm" => {
                        delete = true;
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
    (push, delete)
}

/// True when `path` leaves `workdir`: it climbs with `..`, or it is absolute and not under it.
fn outside_of(path: &str, workdir: Option<&str>) -> bool {
    let p = slashed(path);
    if p.split('/').any(|part| part == "..") {
        return true;
    }
    let absolute = p.starts_with('/') || p.as_bytes().get(1) == Some(&b':');
    match workdir.map(slashed).filter(|w| !w.is_empty()) {
        Some(root) if absolute => {
            let (p, root) = (p.to_ascii_lowercase(), root.to_ascii_lowercase());
            p != root && !p.starts_with(&format!("{root}/"))
        }
        _ => false,
    }
}

/// The facts of a permission request: its categories, exact target, working folder, the
/// "outside the worktree" and "irreversible" hints and the rule "Always" would save. Same
/// sorting as the engine (`honeypot_permissions::categorize`).
pub fn permission_facts(
    tool: &str,
    input: &serde_json::Value,
    workdir: Option<&str>,
) -> PermissionFacts {
    let mut facts = PermissionFacts {
        workdir: workdir.filter(|w| !w.is_empty()).map(str::to_owned),
        ..PermissionFacts::default()
    };
    if EDIT_TOOLS.contains(&tool) {
        facts.categories.push(PermissionCategory::EditFiles);
        facts.target = tool_path(input).map(str::to_owned);
        facts.outside = facts
            .target
            .as_deref()
            .is_some_and(|p| outside_of(p, workdir));
    } else if NETWORK_TOOLS.contains(&tool) {
        facts.categories.push(PermissionCategory::Network);
        facts.target = ["url", "query"]
            .iter()
            .find_map(|f| input.get(*f).and_then(serde_json::Value::as_str))
            .map(str::to_owned);
    } else if let Some(command) = command_line(input) {
        facts.categories.push(PermissionCategory::RunCommands);
        let (push, delete) = command_effects(&command);
        if push {
            facts.categories.push(PermissionCategory::GitPush);
        }
        if delete {
            facts.categories.push(PermissionCategory::DeleteFiles);
        }
        facts.target = Some(command.trim().to_owned());
    }
    facts.irreversible = facts.categories.iter().any(|c| c.irreversible());
    facts.rules = facts
        .categories
        .iter()
        .map(|category| match &facts.target {
            Some(subject) => format!("{}: [{}]", category.name(), yaml_quoted(subject)),
            None => format!("{}: allow", category.name()),
        })
        .collect();
    if facts.rules.is_empty() && !tool.is_empty() {
        // An unknown tool: the engine remembers the tool itself.
        facts.rules.push(format!("tools: [{tool}]"));
    }
    facts
}

/// A YAML double-quoted scalar.
fn yaml_quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Lines (i18n keys) summarising what an agent with this permission profile may do.
pub fn permission_lines(profile: PermissionProfile) -> &'static [&'static str] {
    match profile {
        PermissionProfile::ReadOnly => &["ui.chats.perm.read_home", "ui.chats.perm.no_write"],
        PermissionProfile::ReadPlusTools => &[
            "ui.chats.perm.read_home",
            "ui.chats.perm.read_repos",
            "ui.chats.perm.ask_write",
        ],
        PermissionProfile::WriteWorktree => &[
            "ui.chats.perm.write_repos",
            "ui.chats.perm.read_home",
            "ui.chats.perm.ask_other",
        ],
        PermissionProfile::WriteHome => &[
            "ui.chats.perm.write_home",
            "ui.chats.perm.read_repos",
            "ui.chats.perm.ask_other",
        ],
    }
}

#[cfg(test)]
mod tests;
