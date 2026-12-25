//! A session without built-in tools (`tools.allow: []`): the concierge and the small jobs, which
//! read what others wrote (spec §17).
//!
//! Codex has no allow list, so its tools are taken away one by one. Some models still get
//! `apply_patch` whatever the settings say: each turn also runs without an *execution
//! environment*, and Codex then refuses every tool that touches a file or runs a command. Last,
//! HoneyPot refuses what is asked and ends a session where a built-in tool shows up.
//!
//! Names checked against codex 0.180.0; `tests/codex_no_tools.rs` reads what a model is given.

use std::collections::BTreeSet;

use honeypot_core::HONEYPOT_MCP_SERVER;
use serde_json::{Map, Value, json};

use crate::SessionSpec;
use crate::acp::session_mcp_servers;

/// The features that give the model a tool, or that run something of the user. Codex warns about
/// a name it does not know, and goes on.
const FEATURES: [&str; 36] = [
    "agent_message_board",
    "agent_message_board_mcp",
    "apply_patch_freeform",
    "apps",
    "artifact",
    "browser_use",
    "browser_use_external",
    "chronicle",
    "code_mode",
    "code_mode_only",
    "computer_use",
    "config_tools",
    "context_management",
    "current_time_reminder",
    "default_mode_request_user_input",
    "enable_mcp_apps",
    "goals",
    "hooks",
    "host_skills_read",
    "image_generation",
    "in_app_browser",
    "in_app_local_automation",
    "memories",
    "model_catalog_lookup",
    "multi_agent",
    "multi_agent_v2",
    "multi_env_copy_file",
    "plugins",
    "remote_plugin",
    "request_permissions_tool",
    "send_message_to_user_async",
    "shell_tool",
    "skill_mcp_dependency_install",
    "sleep_tool",
    "standalone_web_search",
    "tool_suggest",
];

/// Also features, named apart for what they give: a terminal and a file reader.
const READERS: [&str; 2] = ["unified_exec", "view_image"];

/// Settings that are not features. An older Codex reads some of them otherwise, and refuses the
/// session: see [`without_recent_settings`].
const RECENT: [&str; 3] = [
    "agents.enabled",
    "tools.experimental_request_user_input.enabled",
    "tools.update_plan.enabled",
];

/// The server Codex names when the model lists or reads the resources of the MCP servers: here,
/// those of the session only.
const RESOURCES_SERVER: &str = "codex";

/// What a session without built-in tools may still call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NoTools {
    servers: BTreeSet<String>,
}

impl NoTools {
    /// `None` when the session keeps its tools.
    pub fn of(spec: &SessionSpec) -> Option<Self> {
        if !asked_by(spec) {
            return None;
        }
        let given = session_mcp_servers(spec);
        let given = given.as_array().into_iter().flatten();
        let mut servers: BTreeSet<String> = given
            .filter_map(|server| server["name"].as_str().map(str::to_owned))
            .collect();
        servers.extend([HONEYPOT_MCP_SERVER, RESOURCES_SERVER].map(str::to_owned));
        Some(Self { servers })
    }

    /// Whether this item is the call of a tool the session must not have.
    pub fn forbids(&self, item: &Value) -> bool {
        match item["type"].as_str().unwrap_or_default() {
            "mcpToolCall" => !item["server"]
                .as_str()
                .is_some_and(|server| self.servers.contains(server)),
            "commandExecution"
            | "fileChange"
            | "dynamicToolCall"
            | "collabAgentToolCall"
            | "webSearch"
            | "imageView"
            | "imageGeneration" => true,
            _ => false,
        }
    }
}

/// Whether the session must have no built-in tool.
pub(super) fn asked_by(spec: &SessionSpec) -> bool {
    spec.tools.allow.as_ref().is_some_and(Vec::is_empty)
}

/// Takes the tools away in `config`, the overrides of the session. `user`: the settings of the
/// user, whose MCP servers are switched off.
pub(super) fn take_away(config: &mut Map<String, Value>, user: &Value) {
    for feature in FEATURES.iter().chain(&READERS) {
        config.insert(format!("features.{feature}"), json!(false));
    }
    for key in RECENT {
        config.insert(key.to_owned(), json!(false));
    }
    config.insert("web_search".into(), json!("disabled"));
    // What would still act has to ask, and it is HoneyPot that answers: no.
    config.insert("sandbox_mode".into(), json!("read-only"));
    config.insert("approval_policy".into(), json!("on-request"));
    config.insert("approvals_reviewer".into(), json!("user"));
    switch_off_servers(config, user);
}

/// Switches off the MCP servers of the user, in `config`.
pub(super) fn switch_off_servers(config: &mut Map<String, Value>, user: &Value) {
    let servers: Map<String, Value> = user["mcp_servers"]
        .as_object()
        .into_iter()
        .flat_map(Map::keys)
        .map(|name| (name.clone(), json!({"enabled": false})))
        .collect();
    if !servers.is_empty() {
        config.insert("mcp_servers".into(), Value::Object(servers));
    }
}

/// The same parameters for a Codex that refuses the settings it does not know. The session is as
/// closed without them: the call of a sub-agent ends it.
pub(super) fn without_recent_settings(mut params: Value) -> Value {
    if let Some(config) = params["config"].as_object_mut() {
        config.retain(|key, _| !RECENT.contains(&key.as_str()));
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolSelection;
    use crate::codex::params;

    fn spec() -> SessionSpec {
        SessionSpec {
            tools: ToolSelection {
                allow: Some(Vec::new()),
                deny: None,
            },
            mcp_config: Some(json!({"mcpServers": [{"type": "http", "name": "honeypot",
                "url": "http://h", "headers": []}]})),
            ..SessionSpec::default()
        }
    }

    #[test]
    fn everything_that_gives_a_tool_is_off() {
        assert!(params::adds_to_user_settings(&spec()));
        let user = json!({"mcp_servers": {"files": {"command": "npx"}, "my.notes": {"url": "http://n"},
            "honeypot": {"url": "http://old", "enabled": false}}});
        let params = params::thread(&spec(), &user);
        let config = &params["config"];
        for key in [
            "features.shell_tool",
            "features.unified_exec",
            "features.view_image",
            "features.hooks",
            "features.plugins",
            "agents.enabled",
        ] {
            assert_eq!(config[key], false, "{key}");
        }
        assert_eq!(config["web_search"], "disabled");
        assert_eq!(config["sandbox_mode"], "read-only");
        assert_eq!(config["approval_policy"], "on-request");
        assert_eq!(config["approvals_reviewer"], "user");
        let servers = &config["mcp_servers"];
        assert_eq!(servers["files"], json!({"enabled": false}));
        assert_eq!(servers["my.notes"], json!({"enabled": false}));
        // The server of HoneyPot stays on, whatever the user has under its name.
        assert_eq!(servers["honeypot"]["url"], "http://h");
        assert_eq!(servers["honeypot"]["enabled"], true);

        let older = without_recent_settings(params);
        assert!(older["config"].get("agents.enabled").is_none());
        assert_eq!(older["config"]["features.shell_tool"], false);
    }

    #[test]
    fn only_an_empty_list_takes_the_tools_away() {
        for allow in [None, Some(vec!["Read".to_owned()])] {
            let spec = SessionSpec {
                tools: ToolSelection { allow, deny: None },
                ..SessionSpec::default()
            };
            assert_eq!(NoTools::of(&spec), None);
            assert_eq!(params::thread(&spec, &Value::Null), json!({"config": {}}));
        }
    }

    #[test]
    fn only_the_tools_of_the_session_may_be_called() {
        let no_tools = NoTools::of(&spec()).unwrap();
        let mcp = |server: &str| json!({"type": "mcpToolCall", "server": server, "tool": "t"});
        for allowed in [
            mcp("honeypot"),
            mcp("codex"),
            json!({"type": "agentMessage"}),
            json!({"type": "reasoning"}),
        ] {
            assert!(!no_tools.forbids(&allowed), "{allowed}");
        }
        for forbidden in [
            mcp("files"),
            json!({"type": "commandExecution"}),
            json!({"type": "fileChange"}),
            json!({"type": "webSearch"}),
            json!({"type": "imageView"}),
            json!({"type": "collabAgentToolCall"}),
        ] {
            assert!(no_tools.forbids(&forbidden), "{forbidden}");
        }
    }
}
