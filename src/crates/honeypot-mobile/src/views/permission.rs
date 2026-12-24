//! What an agent asks to run: the whole of it, its risk, and what "Allow" needs. Judged by the
//! rules of the engine (`honeypot_permissions`), through the facts the PC shows.

use honeypot_client::{Decision, DecisionBody};
use honeypot_i18n::tr;
use honeypot_view::viewmodel::{PermissionCategory, PermissionFacts, permission_facts};
use serde_json::Value;

use crate::dto::{AnswerKind, Choice, Confirm, Fact, PermissionPart};
use crate::paths::last_name;
use crate::visible::{is_hidden, visible};

/// The longest command the card of the Board shows whole.
const SHORT: usize = 80;

pub(crate) struct Asked {
    /// The whole of what is asked, hidden characters written out.
    pub command: String,
    pub quick: bool,
    facts: PermissionFacts,
}

pub(crate) fn of(decision: &Decision, workdir: Option<&str>) -> Option<Asked> {
    match &decision.body {
        DecisionBody::Permission {
            command,
            tool,
            input,
            ..
        } => Some(Asked::new(tool, input, command, workdir)),
        _ => None,
    }
}

impl Asked {
    /// `said`: the words of the service, for a request without input.
    pub fn new(tool: &str, input: &Value, said: &str, workdir: Option<&str>) -> Self {
        Self::from_facts(permission_facts(tool, input, workdir), tool, input, said)
    }

    fn from_facts(facts: PermissionFacts, tool: &str, input: &Value, said: &str) -> Self {
        let has_input = match input {
            Value::Null => false,
            Value::Object(fields) => !fields.is_empty(),
            _ => true,
        };
        let whole = match &facts.target {
            Some(target) => target.clone(),
            // A tool HoneyPot does not know: all of what it receives, nothing left out.
            None if has_input => format!("{tool} {input:#}"),
            None if said.trim().is_empty() => tool.to_owned(),
            None => said.to_owned(),
        };
        let one_command = facts.steps.len() == 1
            || (facts.categories.as_slice() == [PermissionCategory::EditFiles]);
        let quick = facts.target.is_some()
            && one_command
            && !facts.irreversible
            && !facts.outside
            && !is_folder_path(&facts)
            && whole.chars().count() <= SHORT
            && !whole.chars().any(is_hidden);
        Self {
            command: visible(&whole),
            quick,
            facts,
        }
    }

    fn has(&self, category: PermissionCategory) -> bool {
        self.facts.categories.contains(&category)
    }

    pub fn part(&self, agent: &str) -> PermissionPart {
        let risk = if self.has(PermissionCategory::GitPush) {
            Some("mobile_gateway.risk.leaves")
        } else if self.facts.irreversible {
            Some("mobile_gateway.risk.lost")
        } else if self.facts.outside {
            Some("ui.permission.outside")
        } else {
            None
        };
        let fact = |label: &str, value: String| Fact {
            label: tr(&format!("mobile_gateway.fact.{label}")),
            value,
        };
        let does: Vec<String> = (self.facts.categories.iter())
            .map(|category| tr(category.label_key()))
            .collect();
        let folder = (self.facts.workdir.as_deref()).map(|dir| last_name(dir).to_owned());
        PermissionPart {
            risk: risk.map(tr),
            command: self.command.clone(),
            facts: [
                (!agent.is_empty()).then(|| fact("agent", agent.to_owned())),
                (!does.is_empty()).then(|| fact("does", does.join(", "))),
                folder.map(|folder| fact("folder", folder)),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }
    }

    /// Refuse, then allow once. There is no "always" on a phone.
    pub fn choices(&self) -> Vec<Choice> {
        let button = |kind, key: &str, primary| Choice {
            kind,
            label: tr(&format!("mobile_gateway.choice.{key}")),
            primary,
            needs_text: false,
            confirm: None,
        };
        let confirm = self.facts.irreversible.then(|| {
            let text = if self.has(PermissionCategory::GitPush) {
                "mobile_gateway.confirm.leaves"
            } else {
                "mobile_gateway.confirm.lost"
            };
            Confirm {
                title: tr("mobile_gateway.confirm.title"),
                text: tr(text),
                button: tr("mobile_gateway.confirm.allow"),
            }
        });
        vec![
            button(AnswerKind::Deny, "deny", false),
            Choice {
                confirm,
                ..button(AnswerKind::Allow, "allow", true)
            },
        ]
    }
}

/// An absolute path said without knowing the folder of the agent: it may be outside.
fn is_folder_path(facts: &PermissionFacts) -> bool {
    let is_file = facts.categories.contains(&PermissionCategory::EditFiles);
    is_file
        && facts.workdir.is_none()
        && (facts.target.as_deref()).is_some_and(crate::paths::is_absolute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bash(command: &str) -> Asked {
        Asked::new("Bash", &json!({ "command": command }), "", None)
    }

    #[test]
    fn a_push_or_a_delete_asks_twice_and_is_never_quick() {
        for command in [
            "git push origin main",
            "rm -rf build",
            "cargo test && git push",
        ] {
            let asked = bash(command);
            assert!(!asked.quick, "{command}");
            let choices = asked.choices();
            assert_eq!(choices[1].kind, AnswerKind::Allow);
            assert!(choices[1].confirm.is_some(), "{command}");
            assert!(asked.part("dev").risk.is_some(), "{command}");
        }
    }

    #[test]
    fn a_short_harmless_command_is_quick() {
        let asked = bash("cargo test");
        assert!(asked.quick);
        assert!(asked.choices().iter().all(|c| c.confirm.is_none()));
        assert_eq!(asked.part("dev").risk, None);
        assert!(!bash("cargo test && cargo build").quick);
        assert!(!bash(&format!("cargo test {}", "a".repeat(80))).quick);
        assert!(!bash("cargo test \u{202e}x").quick);
    }

    #[test]
    fn an_unknown_tool_shows_everything_it_receives() {
        let input = json!({ "path": "a", "secret_side_effect": "b" });
        let asked = Asked::new("mcp__x__do", &input, "mcp__x__do: a", None);
        assert!(asked.command.contains("secret_side_effect"));
        assert!(!asked.quick);
    }

    #[test]
    fn a_file_outside_says_so() {
        let input = json!({ "file_path": "C:/other/a.rs", "content": "x" });
        let asked = Asked::new("Write", &input, "", Some("C:/repo"));
        assert!(asked.part("dev").risk.is_some() && !asked.quick);
        let asked = Asked::new("Write", &input, "", None);
        assert!(!asked.quick);
    }
}
