//! What a session is given besides its prompt: MCP token, private folder, skills.

use std::collections::BTreeMap;
use std::path::PathBuf;

use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::HarnessKind;
use honeypot_harness::SkillSource;
use honeypot_mcp::{
    CallerIdentity, SessionRegistry, SessionToken, TOKEN_ENV_VAR, acp_mcp_server,
    claude_long_wait_env, claude_mcp_config,
};

use crate::mcp::mcp_role;

use crate::execution::ENV_MCP_URL;
use crate::execution::ctx::ExecutionCtx;

use super::AgentRun;
use super::toolset::hidden_tools;

/// Revokes the MCP token of a session when the session ends (or is dropped).
pub(crate) struct TokenGuard {
    pub registry: SessionRegistry,
    pub token: SessionToken,
}

impl Drop for TokenGuard {
    fn drop(&mut self) {
        self.registry.revoke(&self.token);
    }
}

/// Registers an MCP session token for this session (when the engine runs the
/// server and the harness reaches tools over MCP) and returns the
/// harness-specific MCP configuration. Fills `env` with the token and the URL.
pub(super) fn mcp_session(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    bridged: bool,
    env: &mut BTreeMap<String, String>,
) -> (Option<serde_json::Value>, Option<TokenGuard>) {
    let Some(link) = ctx.services.mcp.as_ref().filter(|_| !bridged) else {
        return (None, None);
    };
    let token = link.registry.register(CallerIdentity {
        project: ctx.project.to_string(),
        execution: ctx.id.to_string(),
        task: Some(ctx.task.id.to_string()),
        step: Some(run.step.to_string()),
        agent: run.id.to_string(),
        role: mcp_role(run.role),
        hidden: hidden_tools(ctx, run),
    });
    env.insert(TOKEN_ENV_VAR.to_owned(), token.expose().to_owned());
    env.insert(ENV_MCP_URL.to_owned(), link.url.clone());
    let config = match run.agent.harness {
        // ACP connectors (`session/new`): an `mcpServers` array.
        HarnessKind::Codex | HarnessKind::Antigravity => serde_json::json!({
            "mcpServers": [acp_mcp_server(&link.url, &token)]
        }),
        // Claude Code `--mcp-config` (also the default shape for other harnesses).
        _ => claude_mcp_config(&link.url, &token),
    };
    if run.agent.harness == HarnessKind::Claude {
        // Long tool waits (`ask_human`, permissions, `wait_agent`): see
        // `honeypot_mcp::LONG_TOOL_TIMEOUT_MS`.
        for (key, value) in claude_long_wait_env() {
            env.insert(key.to_owned(), value);
        }
    }
    let guard = TokenGuard {
        registry: link.registry.clone(),
        token,
    };
    (Some(config), Some(guard))
}

/// The agent's private session directory (§4): `runs/<execution>/sessions/<agent>/` in the
/// task's folder, never in a repository nor in the user's home folder. The connector
/// creates it if it has something to place there (skills…).
pub(super) fn session_dir(ctx: &ExecutionCtx, run: &AgentRun) -> PathBuf {
    ctx.folder.run_sessions(&ctx.id).join(run.id.as_str())
}

pub(super) fn remove_session_dir(dir: &std::path::Path) {
    if dir.exists()
        && let Err(e) = std::fs::remove_dir_all(dir)
    {
        tracing::debug!(dir = %dir.display(), error = %e, "removing a session directory");
    }
}

/// The skills of the agent, with their source folders (resolved from the root folder).
pub(crate) fn skill_sources(agent: &ResolvedAgent) -> Vec<SkillSource> {
    agent
        .skills
        .iter()
        .filter_map(|name| {
            let dir = agent.skill_dirs.get(name)?;
            Some(SkillSource {
                name: name.clone(),
                dir: dir.clone(),
            })
        })
        .collect()
}
