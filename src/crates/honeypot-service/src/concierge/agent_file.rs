//! The agent file of the concierge, and the agent that runs it.

use super::automatic;
use crate::core::Core;
use honeypot_config::model::AgentDef;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_config::{Catalog, Severity};
use honeypot_core::ToolSelection;
use honeypot_core::concierge::CONCIERGE_AGENT;
use honeypot_core::roles::TeamRole;
use std::path::PathBuf;

/// What the root folder says about the concierge agent.
pub struct AgentFile {
    pub path: PathBuf,
    pub exists: bool,
    /// The definition, when it loaded.
    pub def: Option<AgentDef>,
    /// Its validation errors.
    pub errors: Vec<honeypot_config::Diagnostic>,
    /// There is no file: `def` is the one HoneyPot chose by itself, if any.
    pub automatic: bool,
}

impl AgentFile {
    pub fn valid(&self) -> bool {
        self.def.is_some() && self.errors.is_empty()
    }
}

/// Where the concierge agent file is: the root-level agent named `concierge`, else
/// `agents/concierge.yaml`. Without a file, HoneyPot chooses the definition ([`automatic`]). A
/// file with an error is not replaced: the human wrote it.
pub fn agent_file(core: &Core) -> AgentFile {
    let catalog = core.catalog();
    let (path, def) = match catalog.agents.get(CONCIERGE_AGENT) {
        Some(file) => (file.path.clone(), Some(file.value.clone())),
        None => (
            catalog
                .root
                .join("agents")
                .join(format!("{CONCIERGE_AGENT}.yaml")),
            None,
        ),
    };
    let errors: Vec<_> = catalog
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.path == path)
        .cloned()
        .collect();
    let exists = path.is_file();
    let automatic = def.is_none() && !exists && !path.with_extension("yml").is_file();
    let def = match automatic {
        true => automatic::definition(core, &catalog),
        false => def,
    };
    AgentFile {
        exists,
        path,
        def,
        errors,
        automatic,
    }
}

/// The agent as its sessions run it: no built-in tool, no MCP server, no personal settings
/// (spec §17), whatever the file says.
fn concierge_agent(def: &AgentDef, fallback: Option<ResolvedAgent>) -> ResolvedAgent {
    ResolvedAgent {
        name: def.name.clone(),
        harness: def.harness,
        command: None,
        model: def.model.clone(),
        effort: def.effort.clone(),
        instructions: def.instructions.clone(),
        skills: Vec::new(),
        skill_dirs: Default::default(),
        tools: ToolSelection {
            allow: Some(Vec::new()),
            deny: None,
        },
        permissions: def.permissions.clone(),
        mcp_servers: Vec::new(),
        user_settings: false,
        fallback: fallback.map(Box::new),
    }
}

/// The resolved concierge and its fallback: a root-level agent, run the same way, on a harness
/// that can work without tools.
pub(super) fn resolved(catalog: &Catalog, def: &AgentDef) -> ResolvedAgent {
    let fallback = def
        .fallback
        .as_deref()
        .and_then(|name| catalog.agents.get(name))
        .filter(|f| f.value.harness.runs_concierge())
        .map(|f| concierge_agent(&f.value, None));
    concierge_agent(def, fallback)
}

/// Is the concierge on: a valid definition and the settings allow it.
pub(super) fn enabled(core: &Core, file: &AgentFile) -> bool {
    file.valid() && core.concierge.settings().enabled
}

/// Whether the concierge can work at all, whatever its budget and its quota.
pub(crate) fn is_on(core: &Core) -> bool {
    enabled(core, &agent_file(core))
}

/// The agent to run now: the concierge, or its fallback when the concierge's quota is
/// exhausted. `None` when both are out of quota.
pub(super) fn usable(core: &Core, agent: ResolvedAgent) -> Option<ResolvedAgent> {
    if !core.engine.quota_paused(agent.harness) {
        return Some(agent);
    }
    agent
        .fallback
        .map(|f| *f)
        .filter(|f| !core.engine.quota_paused(f.harness))
}

/// Who does the small jobs: the concierge on what the human chose for them (spec §4 "A model per
/// role"), else the concierge as its file says.
pub(crate) fn small_jobs_agent(core: &Core) -> Option<ResolvedAgent> {
    let file = agent_file(core);
    let def = file.def.as_ref().filter(|_| enabled(core, &file))?;
    let own = resolved(&core.catalog(), def);
    let role = crate::roles::role_choice(core, TeamRole::SmallJobs);
    if let Some(fallback) = &role.fallback {
        tracing::info!(harness = %fallback.wanted.harness, reason = ?fallback.reason,
            "the small jobs run on the model of the concierge");
    }
    let Some(choice) = role.choice else {
        return usable(core, own);
    };
    let mut agent = own.clone();
    honeypot_config::review_run::put_on(&mut agent, &choice.runs_on());
    // It works without tools, whatever it runs on.
    agent.tools.clone_from(&own.tools);
    agent.fallback = Some(Box::new(own));
    usable(core, agent)
}

/// The concierge or its fallback, whichever can run now.
pub(crate) fn agent_now(core: &Core) -> Option<ResolvedAgent> {
    let file = agent_file(core);
    let def = file.def.as_ref().filter(|_| enabled(core, &file))?;
    usable(core, resolved(&core.catalog(), def))
}
