//! The ACP `mcpServers` entries of a session.

use serde_json::{Value, json};

use crate::SessionSpec;

/// The ACP `mcpServers` of a session: HoneyPot's own (from `mcp_config`), then the agent's
/// extra servers ([`SessionSpec::mcp_servers`]); a name already taken is skipped, so the
/// `honeypot` server is never replaced.
pub fn session_mcp_servers(spec: &SessionSpec) -> Value {
    let mut list = match mcp_servers(spec.mcp_config.as_ref()) {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    for server in &spec.mcp_servers {
        let taken = server.name == honeypot_core::HONEYPOT_MCP_SERVER
            || list
                .iter()
                .any(|e| e.get("name").and_then(Value::as_str) == Some(server.name.as_str()));
        if taken {
            tracing::warn!(name = %server.name, "MCP server name already taken: ignored");
            continue;
        }
        list.push(acp_mcp_entry(server));
    }
    Value::Array(list)
}

/// One ACP `mcpServers` entry: stdio `{name, command, args, env: [{name, value}]}`, http/sse
/// `{type, name, url, headers: [{name, value}]}`.
pub fn acp_mcp_entry(server: &crate::McpServer) -> Value {
    let pairs = |m: &std::collections::BTreeMap<String, String>| -> Vec<Value> {
        m.iter()
            .map(|(k, v)| json!({ "name": k, "value": v }))
            .collect()
    };
    match server.transport {
        crate::McpTransport::Stdio => json!({
            "name": server.name,
            "command": server.command.clone().unwrap_or_default(),
            "args": server.args,
            "env": pairs(&server.env),
        }),
        crate::McpTransport::Http | crate::McpTransport::Sse => json!({
            "type": server.transport.as_str(),
            "name": server.name,
            "url": server.url.clone().unwrap_or_default(),
            "headers": pairs(&server.headers),
        }),
    }
}

/// Converts HoneyPot's `mcp_config` (`{"mcpServers": {name: {...}}}` or a bare
/// `{name: {...}}` map, Claude-style) to ACP `mcpServers` entries. A config that already
/// holds ACP entries (`{"mcpServers": [...]}` or a bare array) is passed through unchanged.
pub(super) fn mcp_servers(config: Option<&Value>) -> Value {
    if let Some(list) = config.and_then(|c| c.get("mcpServers").unwrap_or(c).as_array()) {
        return Value::Array(list.clone());
    }
    let Some(map) = config.and_then(|c| c.get("mcpServers").unwrap_or(c).as_object()) else {
        return json!([]);
    };
    let pairs = |v: Option<&Value>| -> Vec<Value> {
        v.and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        json!({"name": k, "value": v.as_str().map_or_else(|| v.to_string(), str::to_owned)})
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let servers = map.iter().map(|(name, cfg)| {
        if let Some(url) = cfg.get("url") {
            let kind = cfg.get("type").and_then(Value::as_str).unwrap_or("http");
            json!({"type": kind, "name": name, "url": url, "headers": pairs(cfg.get("headers"))})
        } else {
            json!({
                "name": name,
                "command": cfg.get("command").cloned().unwrap_or(Value::Null),
                "args": cfg.get("args").cloned().unwrap_or_else(|| json!([])),
                "env": pairs(cfg.get("env")),
            })
        }
    });
    Value::Array(servers.collect())
}
