//! List of known harnesses (spec §6).

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// CLI program that runs an LLM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    /// Claude Code, via the official `claude` binary (V1).
    Claude,
    /// Codex, via `codex app-server` (V1).
    Codex,
    /// Antigravity, via `agy` (V1.1).
    Antigravity,
    /// OpenCode (later).
    Opencode,
    /// Pi (later).
    Pi,
    /// Fake harness that replays scripted scenarios (tests, demos).
    Fake,
}

impl fmt::Display for HarnessKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Opencode => "opencode",
            Self::Pi => "pi",
            Self::Fake => "fake",
        };
        f.write_str(name)
    }
}
