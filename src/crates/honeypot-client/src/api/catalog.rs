//! Orchestrations, agent definitions and project settings read from the catalog.

use super::*;
use serde_json::Value;

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn step_kind(step_type: &str) -> StepKind {
    match step_type {
        "supervised" => StepKind::Supervised,
        "human_gate" => StepKind::HumanGate,
        "action" => StepKind::Action,
        "loop" => StepKind::Loop,
        // `agent`, and a sub-orchestration (agents again, one level down).
        _ => StepKind::Agent,
    }
}

/// Technical detail of a step of an orchestration definition (agent, supervisor, gate kind...).
pub fn step_detail(step: &Value) -> String {
    let step_type = str_field(step, "type").unwrap_or_default();
    let field = match step_type {
        "agent" => "agent",
        "supervised" => "supervisor",
        "human_gate" => "kind",
        "action" => "action",
        "orchestration" => "use",
        _ => "",
    };
    let main = str_field(step, field).unwrap_or_default().to_owned();
    match step.get("allowed_agents").and_then(Value::as_array) {
        Some(agents) if !agents.is_empty() => {
            let names: Vec<&str> = agents.iter().filter_map(Value::as_str).collect();
            format!("{main} → {}", names.join(", "))
        }
        _ => main,
    }
}

/// The top-level steps of an orchestration definition (the `definition` of the catalog).
pub fn orch_steps(definition: &Value) -> Vec<OrchStep> {
    definition
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .map(|s| OrchStep {
                    id: str_field(s, "id").unwrap_or_default().to_owned(),
                    kind: step_kind(str_field(s, "type").unwrap_or_default()),
                    detail: step_detail(s),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn orchestration_summary(
    entry: &ApiCatalogEntry,
    yaml: Option<String>,
    valid: bool,
) -> OrchestrationSummary {
    OrchestrationSummary {
        id: entry.name.clone(),
        scope: scope(&entry.scope),
        file: entry.path.clone(),
        description: str_field(&entry.definition, "description")
            .unwrap_or_default()
            .to_owned(),
        steps: orch_steps(&entry.definition),
        // The service gives the parsed definition; the raw file is read when it is reachable.
        yaml: yaml
            .unwrap_or_else(|| serde_json::to_string_pretty(&entry.definition).unwrap_or_default()),
        valid,
    }
}

pub(super) fn scope(raw: &str) -> Scope {
    if raw == "project" {
        Scope::Project
    } else {
        Scope::Global
    }
}

/// Permission profile shown in the settings, from an agent's `permissions` block.
pub fn permission_profile(permissions: Option<&Value>) -> PermissionProfile {
    let rule = |key: &str| {
        permissions
            .and_then(|p| p.get(key))
            .map(|v| match v {
                Value::String(s) => s.clone(),
                Value::Array(_) => "list".to_owned(),
                _ => String::new(),
            })
            .unwrap_or_default()
    };
    match rule("edit_files").as_str() {
        "workspace" => PermissionProfile::WriteWorktree,
        "allow" => PermissionProfile::WriteHome,
        _ if matches!(rule("run_commands").as_str(), "allow" | "list") => {
            PermissionProfile::ReadPlusTools
        }
        _ => PermissionProfile::ReadOnly,
    }
}

pub fn agent_setting(entry: &ApiCatalogEntry) -> AgentSetting {
    let def = &entry.definition;
    AgentSetting {
        name: entry.name.clone(),
        harness: str_field(def, "harness").unwrap_or_default().to_owned(),
        model: str_field(def, "model").unwrap_or_default().to_owned(),
        permissions: permission_profile(def.get("permissions")),
        scope: scope(&entry.scope),
    }
}

/// `true` when two paths name the same file (the service may write `\\` or `/`).
pub fn same_path(a: &str, b: &str) -> bool {
    a.replace('\\', "/") == b.replace('\\', "/")
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// A permission rule as text: a mode (`ask`) or its allowed patterns joined by commas.
fn rule_text(rule: &Value) -> String {
    match rule {
        Value::String(mode) => mode.clone(),
        Value::Array(_) => strings(Some(rule)).join(", "),
        other => other.to_string(),
    }
}

/// Every field of an agent file in readable form. `diagnostics` are all the diagnostics of the
/// catalog; only those of this file are kept.
pub fn agent_detail(entry: &ApiCatalogEntry, diagnostics: &[ApiDiagnostic]) -> AgentDetail {
    use honeypot_core::{AgentOption, HarnessKind};
    let def = &entry.definition;
    let text = |key: &str| str_field(def, key).map(str::to_owned);
    let harness = text("harness").unwrap_or_default();
    let tools = def.get("tools");
    let tools_allow = tools
        .and_then(|t| t.get("allow"))
        .filter(|v| v.is_array())
        .map(|v| strings(Some(v)));
    let tools_deny = strings(tools.and_then(|t| t.get("deny")));
    let skills = strings(def.get("skills"));
    let mcp_servers: Vec<McpLine> = def
        .get("mcp_servers")
        .and_then(Value::as_array)
        .map(|servers| {
            servers
                .iter()
                .map(|s| {
                    let transport = str_field(s, "type").unwrap_or("stdio").to_owned();
                    let target = match str_field(s, "url") {
                        Some(url) => url.to_owned(),
                        None => {
                            std::iter::once(str_field(s, "command").unwrap_or_default().to_owned())
                                .chain(strings(s.get("args")))
                                .collect::<Vec<_>>()
                                .join(" ")
                        }
                    };
                    McpLine {
                        name: str_field(s, "name").unwrap_or_default().to_owned(),
                        transport,
                        target,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let user_settings = def
        .get("user_settings")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let permissions = [
        "edit_files",
        "run_commands",
        "network",
        "delete_files",
        "git_push",
    ]
    .iter()
    .filter_map(|key| {
        def.get("permissions")
            .and_then(|p| p.get(*key))
            .map(|rule| ((*key).to_owned(), rule_text(rule)))
    })
    .collect();
    let unsupported = serde_json::from_value::<HarnessKind>(Value::String(harness.clone()))
        .map(|kind| {
            [
                (AgentOption::McpServers, !mcp_servers.is_empty()),
                (AgentOption::Skills, !skills.is_empty()),
                (AgentOption::ToolsAllow, tools_allow.is_some()),
                (AgentOption::ToolsDeny, !tools_deny.is_empty()),
                (AgentOption::NoUserSettings, !user_settings),
            ]
            .into_iter()
            .filter(|(option, used)| *used && !kind.supports(*option))
            .map(|(option, _)| option.field().to_owned())
            .collect()
        })
        .unwrap_or_default();
    AgentDetail {
        name: entry.name.clone(),
        scope: scope(&entry.scope),
        file: entry.path.clone(),
        harness,
        model: text("model"),
        effort: text("effort"),
        permissions,
        user_settings,
        tools_allow,
        tools_deny,
        skills,
        mcp_servers,
        fallback: text("fallback"),
        instructions: text("instructions").unwrap_or_default(),
        diagnostics: diagnostics
            .iter()
            .filter(|d| d.path.as_deref().is_some_and(|p| same_path(p, &entry.path)))
            .map(|d| d.message.clone())
            .collect(),
        unsupported,
    }
}

pub fn project_settings(project: &ApiProject, agents: &[ApiCatalogEntry]) -> ProjectSettings {
    ProjectSettings {
        id: project.id.clone(),
        home: project.home_dir.clone().unwrap_or_default(),
        repos: project
            .repos
            .iter()
            .map(|r| RepoSetting {
                name: r.name.clone(),
                path: r.path.clone(),
                // `setup` is not in the project list of the API.
                setup: String::new(),
            })
            .collect(),
        agents: agents.iter().map(agent_setting).collect(),
    }
}
