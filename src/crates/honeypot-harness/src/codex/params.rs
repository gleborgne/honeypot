//! The parameters that open a conversation: what the agent file asks, in the words of Codex.

use honeypot_core::HONEYPOT_MCP_SERVER;
use honeypot_core::capabilities::codex_tool_switch;
use serde_json::{Map, Value, json};

use super::no_tools;
use crate::SessionSpec;
use crate::acp::session_mcp_servers;

/// How long a tool of HoneyPot may take, in seconds: `ask_human` waits for a person.
const HONEYPOT_TOOL_TIMEOUT_SEC: u64 = 24 * 60 * 60;

/// Whether the settings of the user must be read first, because the session adds to them or
/// takes some away.
pub(super) fn adds_to_user_settings(spec: &SessionSpec) -> bool {
    spec.system_prompt.is_some()
        || !spec.additional_dirs.is_empty()
        || spec.read_only
        || no_tools::asked_by(spec)
}

/// The parameters of `thread/start` and `thread/resume`. `user` is the `config` of
/// `config/read`, or null.
pub(super) fn thread(spec: &SessionSpec, user: &Value) -> Value {
    let mut params = json!({ "config": config(spec, user) });
    if !spec.workdir.as_os_str().is_empty() {
        params["cwd"] = json!(spec.workdir);
    }
    if let Some(model) = &spec.model {
        params["model"] = json!(model);
    }
    if let Some(prompt) = &spec.system_prompt {
        // The parameter replaces the instructions of `config.toml`.
        params["developerInstructions"] = match user["developer_instructions"].as_str() {
            Some(own) if !own.trim().is_empty() => json!(format!("{own}\n\n{prompt}")),
            _ => json!(prompt),
        };
    }
    if let Some(id) = &spec.resume {
        params["threadId"] = json!(id);
        params["excludeTurns"] = json!(true);
    }
    params
}

/// What goes on top of `config.toml` for this session. A key may be a dotted path.
fn config(spec: &SessionSpec, user: &Value) -> Value {
    let mut config = Map::new();
    if let Some(effort) = &spec.effort {
        config.insert("model_reasoning_effort".into(), json!(effort));
    }
    let switches = spec
        .tools
        .denied()
        .iter()
        .filter_map(|tool| codex_tool_switch(tool));
    for (key, value) in switches.filter_map(|switch| switch.split_once('=')) {
        // The TOML of these switches (a string, a boolean) is also JSON.
        if let Ok(value) = serde_json::from_str(value) {
            config.insert(key.to_owned(), value);
        }
    }
    let no_tools = no_tools::asked_by(spec);
    if no_tools {
        no_tools::take_away(&mut config, user);
    } else if spec.read_only {
        // What the sandbox stops, Codex asks for: HoneyPot refuses.
        config.insert("sandbox_mode".into(), json!("read-only"));
        config.insert("approval_policy".into(), json!("on-request"));
        // Else the own reviewer of Codex may say yes in the place of HoneyPot.
        config.insert("approvals_reviewer".into(), json!("user"));
        // The sandbox holds commands, not the servers: one of the user may write anywhere.
        no_tools::switch_off_servers(&mut config, user);
    } else if !spec.additional_dirs.is_empty() {
        let mut roots = user["sandbox_workspace_write"]["writable_roots"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for dir in spec.additional_dirs.iter().map(|dir| json!(dir)) {
            if !roots.contains(&dir) {
                roots.push(dir);
            }
        }
        config.insert(
            "sandbox_workspace_write.writable_roots".into(),
            json!(roots),
        );
    }
    let servers: Map<String, Value> = session_mcp_servers(spec)
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(mcp_server)
        .collect();
    if !servers.is_empty() {
        let all = config.entry("mcp_servers").or_insert_with(|| json!({}));
        for (name, mut server) in servers {
            if no_tools || spec.read_only {
                // The user may have switched off a server of the same name.
                server["enabled"] = json!(true);
            }
            all[name] = server;
        }
    }
    Value::Object(config)
}

/// One ACP `mcpServers` entry as an entry of `mcp_servers` in `config.toml`.
fn mcp_server(entry: &Value) -> Option<(String, Value)> {
    let name = entry["name"].as_str()?;
    let pairs = |key: &str| -> Map<String, Value> {
        let list = entry[key].as_array().into_iter().flatten();
        list.filter_map(|pair| Some((pair["name"].as_str()?.to_owned(), pair["value"].clone())))
            .collect()
    };
    let mut server = match entry.get("url") {
        Some(url) => json!({"url": url, "http_headers": pairs("headers")}),
        None => json!({"command": entry["command"], "args": entry["args"], "env": pairs("env")}),
    };
    if name == HONEYPOT_MCP_SERVER {
        // HoneyPot checks by itself what its own tools may do.
        server["default_tools_approval_mode"] = json!("approve");
        server["tool_timeout_sec"] = json!(HONEYPOT_TOOL_TIMEOUT_SEC);
    }
    Some((name.to_owned(), server))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolSelection;

    #[test]
    fn an_empty_session_overrides_nothing() {
        assert_eq!(
            thread(&SessionSpec::default(), &Value::Null),
            json!({"config": {}})
        );
        assert!(!adds_to_user_settings(&SessionSpec::default()));
    }

    #[test]
    fn model_effort_and_denied_tools_are_given() {
        let spec = SessionSpec {
            model: Some("gpt-x".into()),
            effort: Some("high".into()),
            tools: ToolSelection {
                allow: Some(vec!["Read".into()]),
                deny: Some(vec!["WebSearch".into(), "Bash".into(), "WebFetch".into()]),
            },
            resume: Some("t1".into()),
            ..SessionSpec::default()
        };
        assert_eq!(
            thread(&spec, &Value::Null),
            json!({
                "model": "gpt-x",
                "threadId": "t1",
                "excludeTurns": true,
                "config": {
                    "model_reasoning_effort": "high",
                    "web_search": "disabled",
                    "features.shell_tool": false,
                }
            })
        );
    }

    #[test]
    fn a_read_only_session_is_closed_by_the_sandbox() {
        let spec = SessionSpec {
            read_only: true,
            additional_dirs: vec!["/a".into()],
            ..SessionSpec::default()
        };
        assert_eq!(
            thread(&spec, &Value::Null)["config"],
            json!({"sandbox_mode": "read-only", "approval_policy": "on-request", "approvals_reviewer": "user"})
        );
    }

    #[test]
    fn a_read_only_session_has_no_server_of_the_user() {
        let spec = SessionSpec {
            read_only: true,
            mcp_config: Some(json!({"mcpServers": [{"type": "http", "name": "honeypot",
                "url": "http://h", "headers": []}]})),
            ..SessionSpec::default()
        };
        assert!(adds_to_user_settings(&spec));
        let user = json!({"mcp_servers": {"files": {"command": "npx"},
            "honeypot": {"url": "http://old", "enabled": false}}});
        let servers = &thread(&spec, &user)["config"]["mcp_servers"];
        assert_eq!(servers["files"], json!({"enabled": false}));
        assert_eq!(servers["honeypot"]["url"], "http://h");
        assert_eq!(servers["honeypot"]["enabled"], true);
    }

    #[test]
    fn the_settings_of_the_user_are_kept() {
        let spec = SessionSpec {
            system_prompt: Some("Be brief.".into()),
            additional_dirs: vec!["/a".into(), "/b".into()],
            ..SessionSpec::default()
        };
        let user = json!({
            "developer_instructions": "Speak French.",
            "sandbox_workspace_write": {"writable_roots": ["/a", "/mine"]}
        });
        let params = thread(&spec, &user);
        assert_eq!(
            params["developerInstructions"],
            "Speak French.\n\nBe brief."
        );
        assert_eq!(
            params["config"]["sandbox_workspace_write.writable_roots"],
            json!(["/a", "/mine", "/b"])
        );
        assert_eq!(
            thread(&spec, &Value::Null)["developerInstructions"],
            "Be brief."
        );
        assert!(adds_to_user_settings(&spec));
    }

    #[test]
    fn mcp_servers_are_written_as_in_the_config_file() {
        let spec = SessionSpec {
            mcp_config: Some(json!({"mcpServers": [{"type": "http", "name": "honeypot",
                "url": "http://h", "headers": [{"name": "Authorization", "value": "Bearer x"}]}]})),
            mcp_servers: vec![
                serde_json::from_value(
                    json!({"name": "files", "command": "npx", "args": ["fs"], "env": {"A": "1"}}),
                )
                .unwrap(),
            ],
            ..SessionSpec::default()
        };
        assert_eq!(
            thread(&spec, &Value::Null)["config"]["mcp_servers"],
            json!({
                "honeypot": {
                    "url": "http://h",
                    "http_headers": {"Authorization": "Bearer x"},
                    "default_tools_approval_mode": "approve",
                    "tool_timeout_sec": 86400,
                },
                // Not pre-approved: Codex asks.
                "files": {"command": "npx", "args": ["fs"], "env": {"A": "1"}},
            })
        );
    }
}
