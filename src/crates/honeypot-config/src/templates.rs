//! Starting points for new agents and orchestrations (the "from a template" creation path).
//!
//! Templates are YAML text with no prose: the user writes the instructions. Their names are
//! stable identifiers; the app shows them through its own translated labels.

/// Agent templates: `blank` (harness only), `developer` (edits the workspace), `reviewer`
/// (read-only, gives a verdict).
pub const AGENT_TEMPLATES: &[&str] = &["blank", "developer", "reviewer"];

/// Orchestration templates: `single-agent` (one agent step), `plan-then-build` (a plan, a
/// human review of the plan, then the build).
pub const ORCHESTRATION_TEMPLATES: &[&str] = &["single-agent", "plan-then-build"];

/// The YAML text of an agent made from `template`, or `None` for an unknown template.
pub fn agent(template: &str, name: &str) -> Option<String> {
    let body = match template {
        "blank" => "harness: claude\n",
        "developer" => {
            "harness: claude\n\
             effort: medium\n\
             permissions:\n  edit_files: workspace\n  delete_files: ask\n  git_push: deny\n"
        }
        "reviewer" => {
            "harness: claude\n\
             effort: high\n\
             permissions:\n  edit_files: deny\n  delete_files: deny\n  git_push: deny\n"
        }
        _ => return None,
    };
    Some(format!("name: {name}\n{body}"))
}

/// The YAML text of an orchestration made from `template`, its agent steps run by `agent`
/// (`dev` when none is given: validation then reports it if it does not exist).
pub fn orchestration(template: &str, name: &str, agent: Option<&str>) -> Option<String> {
    let agent = agent.unwrap_or("dev");
    let steps = match template {
        "single-agent" => {
            format!("  - id: work\n    type: agent\n    agent: {agent}\n    input: task.md\n")
        }
        "plan-then-build" => format!(
            "  - id: plan\n    type: agent\n    agent: {agent}\n    input: task.md\n    output: plan.md\n\
             \x20 - id: plan-review\n    type: human_gate\n    kind: review\n    show: plan.md\n    on_reject: {{ goto: plan }}\n\
             \x20 - id: build\n    type: agent\n    agent: {agent}\n    input: plan.md\n"
        ),
        _ => return None,
    };
    Some(format!("name: {name}\nsteps:\n{steps}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::model::{AgentDef, Orchestration};

    #[test]
    fn every_template_parses() {
        for t in AGENT_TEMPLATES {
            let def: AgentDef = serde_yaml_ng::from_str(&agent(t, "a").unwrap()).unwrap();
            assert_eq!(def.name, "a");
        }
        for t in ORCHESTRATION_TEMPLATES {
            let o: Orchestration =
                serde_yaml_ng::from_str(&orchestration(t, "o", Some("x")).unwrap()).unwrap();
            assert_eq!(o.name, "o");
        }
        assert!(agent("nope", "a").is_none());
    }
}
