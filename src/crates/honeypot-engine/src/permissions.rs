//! Evaluation of an agent's permission policy (spec §5) before a request reaches
//! the human.
//!
//! A tool request is sorted into the policy categories it touches
//! (`edit_files`, `run_commands`, `network`, `delete_files`, `git_push`), each
//! category is judged by its rule, and the verdicts combine with **deny first**,
//! then ask, then allow. A request the policy cannot categorize goes to the human.
//!
//! Permissions are a guard rail against honest mistakes, not a sandbox (§5): the
//! categorization is heuristic (tool names of Claude Code, a `command` field…).

use std::path::{Component, Path, PathBuf};

use honeypot_config::model::{PermissionMode, PermissionPolicy, PermissionRule};
use serde_json::Value;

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
const PATH_FIELDS: &[&str] = &["file_path", "path", "notebook_path"];

fn str_field<'a>(input: &'a Value, field: &str) -> Option<&'a str> {
    input.get(field).and_then(Value::as_str)
}

fn is_delete_command(command: &str) -> bool {
    command.split(['&', '|', ';', '\n']).any(|part| {
        let mut words = part.split_whitespace();
        matches!(
            words.next(),
            Some("rm" | "rmdir" | "del" | "rd" | "Remove-Item" | "unlink")
        ) || part.contains("git rm ")
    })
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
    } else if let Some(command) = str_field(input, "command") {
        let subject = Some(command.trim().to_owned());
        touches.push(Touch {
            category: Category::RunCommands,
            subject: subject.clone(),
        });
        if command.contains("git push") {
            touches.push(Touch {
                category: Category::GitPush,
                subject: subject.clone(),
            });
        }
        if is_delete_command(command) {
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
    roots.iter().any(|root| path.starts_with(root))
}

fn judge(touch: &Touch, rule: Option<&PermissionRule>, workspace: &[PathBuf]) -> PolicyVerdict {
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

/// Judges a request against `policy`. `workspace`: the directories the agent may
/// freely edit under a `workspace` rule.
pub fn evaluate(
    policy: &PermissionPolicy,
    tool: &str,
    input: &Value,
    workspace: &[PathBuf],
) -> PolicyVerdict {
    let touches = categorize(tool, input);
    if touches.is_empty() {
        return PolicyVerdict::Ask;
    }
    let verdicts: Vec<PolicyVerdict> = touches
        .iter()
        .map(|t| judge(t, t.category.rule(policy), workspace))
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
pub fn allowed_by(
    learned: &PermissionPolicy,
    tool: &str,
    input: &Value,
    workspace: &[PathBuf],
) -> bool {
    let touches = categorize(tool, input);
    !touches.is_empty()
        && touches.iter().all(|t| {
            t.category
                .rule(learned)
                .is_some_and(|rule| judge(t, Some(rule), workspace) == PolicyVerdict::Allow)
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

    #[test]
    fn default_policy_allows_workspace_edits_and_asks_for_commands() {
        let policy = PermissionPolicy::default();
        let inside = ws()[0].join("src/a.rs");
        let input = json!({"file_path": inside.to_string_lossy()});
        assert_eq!(
            evaluate(&policy, "Edit", &input, &ws()),
            PolicyVerdict::Allow
        );
        let outside = std::env::temp_dir().join("elsewhere/a.rs");
        let input = json!({"file_path": outside.to_string_lossy()});
        assert_eq!(evaluate(&policy, "Edit", &input, &ws()), PolicyVerdict::Ask);
        let input = json!({"file_path": "../escape.rs"});
        assert_eq!(
            evaluate(&policy, "Write", &input, &ws()),
            PolicyVerdict::Ask
        );
        let input = json!({"command": "cargo test"});
        assert_eq!(evaluate(&policy, "Bash", &input, &ws()), PolicyVerdict::Ask);
        assert_eq!(
            evaluate(&policy, "mystery", &json!({}), &ws()),
            PolicyVerdict::Ask
        );
    }

    #[test]
    fn patterns_allow_and_deny_wins() {
        let policy = PermissionPolicy {
            run_commands: Some(PermissionRule::Patterns(vec!["cargo *".into()])),
            git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
            ..Default::default()
        };
        let run = |c: &str| evaluate(&policy, "Bash", &json!({"command": c}), &ws());
        assert_eq!(run("cargo test --workspace"), PolicyVerdict::Allow);
        assert_eq!(run("npm test"), PolicyVerdict::Ask);
        let allow_all = PermissionPolicy {
            run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
            ..policy.clone()
        };
        let push = json!({"command": "git push origin main"});
        assert_eq!(
            evaluate(&allow_all, "Bash", &push, &ws()),
            PolicyVerdict::Deny
        );
        let rm = json!({"command": "rm -rf target"});
        assert_eq!(evaluate(&allow_all, "Bash", &rm, &ws()), PolicyVerdict::Ask);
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
}
