//! What an agent brings to its session: MCP servers and skills.

use std::path::{Path, PathBuf};

use honeypot_core::{HONEYPOT_MCP_SERVER, McpServer, McpTransport};
use serde_json::{Value, json};

use crate::SessionSpec;

/// The directory passed with `--add-dir` so Claude Code finds the skills in its
/// `.claude/skills/`: the session directory, when there are skills to install.
pub(super) fn skills_root(spec: &SessionSpec) -> Option<&Path> {
    spec.session_dir
        .as_deref()
        .filter(|_| !spec.skills.is_empty())
}

/// Where the skills of a session are copied: `<session_dir>/.claude/skills/`.
pub fn skills_dir(session_dir: &Path) -> PathBuf {
    session_dir.join(".claude").join("skills")
}

/// Copies the session's skills where Claude Code reads them (see [`skills_dir`]). Returns
/// the directory, or `None` when there is nothing to install.
pub fn install_session_skills(spec: &SessionSpec) -> std::io::Result<Option<PathBuf>> {
    let Some(root) = skills_root(spec) else {
        return Ok(None);
    };
    let dir = skills_dir(root);
    crate::install_skills(&spec.skills, &dir)?;
    Ok(Some(dir))
}

/// One `mcpServers` entry of Claude Code's MCP config for an agent's server.
pub fn claude_mcp_entry(server: &McpServer) -> Value {
    match server.transport {
        McpTransport::Stdio => json!({
            "type": "stdio",
            "command": server.command.clone().unwrap_or_default(),
            "args": server.args,
            "env": server.env,
        }),
        McpTransport::Http | McpTransport::Sse => json!({
            "type": server.transport.as_str(),
            "url": server.url.clone().unwrap_or_default(),
            "headers": server.headers,
        }),
    }
}

/// The `--mcp-config` value: HoneyPot's own config (`spec.mcp_config`) plus the agent's
/// servers. HoneyPot's `honeypot` entry is never replaced. `None` when there is no server.
pub fn merged_mcp_config(spec: &SessionSpec) -> Option<Value> {
    if spec.mcp_servers.is_empty() {
        return spec.mcp_config.clone();
    }
    let mut config = spec
        .mcp_config
        .clone()
        .unwrap_or_else(|| json!({ "mcpServers": {} }));
    if !config.get("mcpServers").is_some_and(Value::is_object) {
        config["mcpServers"] = json!({});
    }
    let servers = config["mcpServers"]
        .as_object_mut()
        .expect("mcpServers is an object");
    for server in &spec.mcp_servers {
        if server.name == HONEYPOT_MCP_SERVER || servers.contains_key(&server.name) {
            tracing::warn!(name = %server.name, "MCP server name already taken: ignored");
            continue;
        }
        servers.insert(server.name.clone(), claude_mcp_entry(server));
    }
    Some(config)
}
