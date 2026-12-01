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

/// Tool-call timeout given to agents, in milliseconds (24 h).
///
/// `ask_human`, `request_permission` and `wait_agent` block until a human (or a sub-agent)
/// answers, which can take hours. Claude Code (docs: code.claude.com/docs/en/env-vars and
/// /docs/en/mcp, "Time limits on MCP tool calls") bounds MCP tool calls three ways:
/// - `MCP_TOOL_TIMEOUT` (env, ms): overall wall-clock limit (default ~28 h). For HTTP servers
///   it also raises the **per-request** timer, which is 60 s by default: it must be set
///   above 60 000 or every long call fails after one minute;
/// - a per-server `timeout` field (ms) in the MCP config, which overrides `MCP_TOOL_TIMEOUT`
///   for that server and is also a floor for the idle timeout (Claude Code >= 2.1.203);
/// - `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT` (env, ms): aborts a call with no response and no
///   progress for that long (5 min by default for HTTP servers); `0` disables it.
///
/// HoneyPot sets all three (see [`claude_mcp_config`] and [`claude_long_wait_env`]). Waits
/// longer than the scheduler's long-wait delay are handled by stopping the agent and
/// resuming its session when the human answers, so this timeout is only a ceiling.
pub const LONG_TOOL_TIMEOUT_MS: u64 = 24 * 60 * 60 * 1000;

/// Environment variables that let Claude Code wait on HoneyPot's tools for
/// [`LONG_TOOL_TIMEOUT_MS`]: `MCP_TOOL_TIMEOUT` and `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT=0`.
pub fn claude_long_wait_env() -> Vec<(&'static str, String)> {
    vec![
        ("MCP_TOOL_TIMEOUT", LONG_TOOL_TIMEOUT_MS.to_string()),
        ("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", "0".to_owned()),
    ]
}

/// JSON for Claude Code's `--mcp-config` (inline JSON string or file contents), with a
/// per-server `timeout` of [`LONG_TOOL_TIMEOUT_MS`].
///
/// Use together with `--permission-prompt-tool mcp__honeypot__request_permission`.
pub fn claude_mcp_config(url: &str, token: &SessionToken) -> Value {
    json!({
        "mcpServers": {
            SERVER_NAME: {
                "type": "http",
                "url": url,
                "headers": { "Authorization": format!("Bearer {}", token.expose()) },
                "timeout": LONG_TOOL_TIMEOUT_MS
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
                "headers": { "Authorization": format!("Bearer ${{{TOKEN_ENV_VAR}}}") },
                "timeout": LONG_TOOL_TIMEOUT_MS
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
