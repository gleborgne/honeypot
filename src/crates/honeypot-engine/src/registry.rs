//! Harnesses available to the engine, by [`HarnessKind`].

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::HarnessKind;
use honeypot_harness::{Harness, OwnMeans};

#[derive(Clone)]
struct Entry {
    harness: Arc<dyn Harness>,
    bridge_tools: bool,
}

#[derive(Clone, Default)]
pub struct HarnessRegistry {
    entries: HashMap<HarnessKind, Entry>,
}

impl fmt::Debug for HarnessRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut kinds: Vec<String> = self.entries.keys().map(ToString::to_string).collect();
        kinds.sort();
        f.debug_struct("HarnessRegistry")
            .field("kinds", &kinds)
            .finish()
    }
}

impl HarnessRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a harness whose agents reach HoneyPot's tools through the MCP server.
    pub fn register(&mut self, kind: HarnessKind, harness: Arc<dyn Harness>) -> &mut Self {
        self.entries.insert(
            kind,
            Entry {
                harness,
                bridge_tools: false,
            },
        );
        self
    }

    /// Registers a harness without an MCP client (the fake harness): the engine itself
    /// executes the HoneyPot tool calls that appear in its event stream
    /// (see [`crate::tools::engine_tool_name`]).
    pub fn register_bridged(&mut self, kind: HarnessKind, harness: Arc<dyn Harness>) -> &mut Self {
        self.entries.insert(
            kind,
            Entry {
                harness,
                bridge_tools: true,
            },
        );
        self
    }

    pub fn get(&self, kind: HarnessKind) -> Option<Arc<dyn Harness>> {
        self.entries.get(&kind).map(|e| Arc::clone(&e.harness))
    }

    /// The registered harnesses, always in the same order.
    pub fn kinds(&self) -> Vec<HarnessKind> {
        let mut kinds: Vec<_> = self.entries.keys().copied().collect();
        kinds.sort_by_key(|kind| *kind as u8);
        kinds
    }

    /// The harnesses an agent may choose for the agents it creates: those of this machine. One
    /// of kind `acp` needs a command, which only a profile gives.
    pub fn choices(&self) -> Vec<HarnessKind> {
        let mut kinds: Vec<HarnessKind> = self
            .entries
            .iter()
            .filter(|(kind, e)| **kind != HarnessKind::Acp && e.harness.is_installed())
            .map(|(kind, _)| *kind)
            .collect();
        kinds.sort_by_key(ToString::to_string);
        kinds
    }

    /// What the harness of `agent` does by itself. Nothing when it is not registered.
    pub fn own_means(&self, agent: &ResolvedAgent) -> OwnMeans {
        self.entries
            .get(&agent.harness)
            .map_or_else(OwnMeans::default, |e| e.harness.own_means(&agent.tools))
    }

    /// The tools a session without a run (chat, concierge) is not shown.
    pub(crate) fn hidden_outside_runs(&self, agent: &ResolvedAgent) -> Vec<String> {
        let hidden = self.own_means(agent).permissions;
        hidden
            .then(|| "request_permission".to_owned())
            .into_iter()
            .collect()
    }

    pub fn bridges_tools(&self, kind: HarnessKind) -> bool {
        self.entries.get(&kind).is_some_and(|e| e.bridge_tools)
    }
}
