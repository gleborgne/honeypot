//! Internal MCP server plugged into every agent HoneyPot launches (spec section 10).
//!
//! The crate owns transport (MCP Streamable HTTP on loopback), per-session authentication
//! and the tool catalogue. Tool semantics are delegated to a [`ToolBackend`] implemented by
//! the engine.
//!
//! Authentication: each agent gets a [`SessionToken`] from [`SessionRegistry::register`] and
//! sends it as `Authorization: Bearer <token>` or `X-HoneyPot-Session: <token>`. Harnesses
//! that cannot set headers directly can read it from the [`TOKEN_ENV_VAR`] environment
//! variable (see [`config`]).

pub mod backend;
pub mod config;
pub mod identity;
pub mod server;
pub mod tools;

pub use backend::*;
pub use config::{
    LONG_TOOL_TIMEOUT_MS, SERVER_NAME, TOKEN_ENV_VAR, acp_mcp_server, claude_long_wait_env,
    claude_mcp_config, claude_mcp_config_env,
};
pub use identity::{CallerIdentity, Role, SessionRegistry, SessionToken};
pub use server::{McpServer, McpServerHandle, ServerError, router, tools_bytes};
pub use tools::{ToolSpec, catalogue};
