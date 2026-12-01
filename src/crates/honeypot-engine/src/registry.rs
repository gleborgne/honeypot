//! Harnesses available to the engine, by [`HarnessKind`].

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use honeypot_core::HarnessKind;
use honeypot_harness::Harness;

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

    pub fn bridges_tools(&self, kind: HarnessKind) -> bool {
        self.entries.get(&kind).is_some_and(|e| e.bridge_tools)
    }
}
