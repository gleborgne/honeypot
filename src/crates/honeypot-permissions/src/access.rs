//! The access mode the human chose for a live agent, on top of the rules.
//!
//! A mode only moves the line between "allowed" and "ask": a denial of the rules stays a
//! denial in every mode.

use honeypot_config::model::{PermissionMode, PermissionPolicy, PermissionRule};
use honeypot_core::AccessMode;
use serde_json::Value;

use crate::{Dirs, PolicyVerdict, allowed_by, categorize};

/// The verdict of `mode` for a request the rules judged `rules`. `learned` tells whether an
/// earlier "allow always" covers it.
pub fn decide(
    mode: AccessMode,
    rules: PolicyVerdict,
    learned: impl FnOnce() -> bool,
    tool: &str,
    input: &Value,
    dirs: &Dirs<'_>,
) -> PolicyVerdict {
    if rules == PolicyVerdict::Deny {
        return rules;
    }
    let allowed = match mode {
        AccessMode::Full => true,
        // Reading a file of the workspace is the only thing without a category the rules allow.
        AccessMode::AskAll => rules == PolicyVerdict::Allow && categorize(tool, input).is_empty(),
        AccessMode::FollowRules => rules == PolicyVerdict::Allow || learned(),
        AccessMode::EditFreely => {
            rules == PolicyVerdict::Allow || edits_workspace(tool, input, dirs) || learned()
        }
    };
    if allowed {
        PolicyVerdict::Allow
    } else {
        PolicyVerdict::Ask
    }
}

/// The request only edits files of the workspace.
fn edits_workspace(tool: &str, input: &Value, dirs: &Dirs<'_>) -> bool {
    let edits = PermissionPolicy {
        edit_files: Some(PermissionRule::Mode(PermissionMode::Workspace)),
        ..PermissionPolicy::default()
    };
    allowed_by(&edits, tool, input, dirs)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::evaluate;

    fn verdict(
        mode: AccessMode,
        policy: &PermissionPolicy,
        tool: &str,
        input: Value,
    ) -> PolicyVerdict {
        let workspace = [PathBuf::from("/work")];
        let dirs = Dirs {
            workspace: &workspace,
            artifacts: &[],
        };
        let rules = evaluate(policy, tool, &input, &dirs);
        decide(mode, rules, || false, tool, &input, &dirs)
    }

    fn all(mode: PermissionMode) -> PermissionPolicy {
        let rule = Some(PermissionRule::Mode(mode));
        PermissionPolicy {
            edit_files: rule.clone(),
            run_commands: rule.clone(),
            network: rule.clone(),
            delete_files: rule.clone(),
            git_push: rule,
        }
    }

    #[test]
    fn no_mode_widens_a_denial() {
        for mode in AccessMode::ALL {
            for (tool, input) in [
                ("Edit", json!({"file_path": "/work/a"})),
                ("Bash", json!({"command": "git push"})),
                ("WebFetch", json!({"url": "https://a.b"})),
            ] {
                assert_eq!(
                    verdict(mode, &all(PermissionMode::Deny), tool, input),
                    PolicyVerdict::Deny,
                    "{mode:?} {tool}"
                );
            }
        }
    }

    #[test]
    fn ask_all_asks_for_what_the_rules_allow_but_reads_freely() {
        let policy = all(PermissionMode::Allow);
        let ask = |tool, input| verdict(AccessMode::AskAll, &policy, tool, input);
        assert_eq!(ask("Bash", json!({"command": "ls"})), PolicyVerdict::Ask);
        assert_eq!(
            ask("Edit", json!({"file_path": "/work/a"})),
            PolicyVerdict::Ask
        );
        assert_eq!(
            ask("Read", json!({"file_path": "/work/a"})),
            PolicyVerdict::Allow
        );
    }

    #[test]
    fn edit_freely_allows_edits_of_the_workspace_only() {
        let policy = all(PermissionMode::Ask);
        let free = |tool, input| verdict(AccessMode::EditFreely, &policy, tool, input);
        assert_eq!(
            free("Edit", json!({"file_path": "/work/a"})),
            PolicyVerdict::Allow
        );
        assert_eq!(
            free("Edit", json!({"file_path": "/etc/a"})),
            PolicyVerdict::Ask
        );
        assert_eq!(free("Bash", json!({"command": "rm a"})), PolicyVerdict::Ask);
    }

    #[test]
    fn full_access_never_asks() {
        let policy = all(PermissionMode::Ask);
        for (tool, input) in [
            ("Bash", json!({"command": "rm a"})),
            ("mcp__other__tool", json!({})),
        ] {
            assert_eq!(
                verdict(AccessMode::Full, &policy, tool, input),
                PolicyVerdict::Allow
            );
        }
    }
}
