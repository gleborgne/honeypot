//! Helpers producing the MCP configuration each harness needs to reach the server.

use serde_json::{Value, json};

use crate::identity::SessionToken;

/// Name under which the server is registered in the agent's MCP configuration. Claude Code
/// exposes its tools as `mcp__honeypot__<tool>`.
pub const SERVER_NAME: &str = "honeypot";

/// Environment variable agents/harnesses can use to carry the token when a client cannot set
/// custom headers directly (e.g. Codex `bearer_token_env_var = "HONEYPOT_MCP_TOKEN"`, or
/// Claude Code's `${HONEYPOT_MCP_TOKEN}` expansion inside `--mcp-config` headers).
pub const TOKEN_ENV_VAR: &str = "HONEYPOT_MCP_TOKEN";

/// JSON for Claude Code's `--mcp-config` (inline JSON string or file contents).
///
/// Use together with `--permission-prompt-tool mcp__honeypot__request_permission`.
pub fn claude_mcp_config(url: &str, token: &SessionToken) -> Value {
    json!({
        "mcpServers": {
            SERVER_NAME: {
                "type": "http",
                "url": url,
                "headers": { "Authorization": format!("Bearer {}", token.expose()) }
            }
        }
    })
}

/// Same as [`claude_mcp_config`] but the header references an environment variable instead of
/// embedding the secret (the process must then be launched with [`TOKEN_ENV_VAR`] set).
pub fn claude_mcp_config_env(url: &str) -> Value {
    json!({
        "mcpServers": {
            SERVER_NAME: {
                "type": "http",
                "url": url,
                "headers": { "Authorization": format!("Bearer ${{{TOKEN_ENV_VAR}}}") }
            }
        }
    })
}

/// One entry of the ACP `mcpServers` array (`session/new`, `session/load`): the HTTP variant,
/// whose headers are a list of `{name, value}` pairs.
pub fn acp_mcp_server(url: &str, token: &SessionToken) -> Value {
    json!({
        "type": "http",
        "name": SERVER_NAME,
        "url": url,
        "headers": [
            { "name": "Authorization", "value": format!("Bearer {}", token.expose()) }
        ]
    })
}
