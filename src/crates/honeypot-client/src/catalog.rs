//! Orchestrations, agents and the settings of a project.

use super::*;
use honeypot_core::ProjectId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    Project,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrchStep {
    pub id: String,
    pub kind: StepKind,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrchestrationSummary {
    pub id: String,
    pub scope: Scope,
    pub file: String,
    pub description: String,
    pub steps: Vec<OrchStep>,
    pub yaml: String,
    pub valid: bool,
}

/// One MCP server of an agent, as a line to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpLine {
    pub name: String,
    /// `stdio`, `http` or `sse`.
    pub transport: String,
    /// The command line (`stdio`) or the URL.
    pub target: String,
}

/// An agent definition of the catalog, every field readable (the Agents screen).
#[derive(Debug, Clone, PartialEq)]
pub struct AgentDetail {
    pub name: String,
    pub scope: Scope,
    /// The YAML file, as the service reports it.
    pub file: String,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `(action, rule)` in the order of the spec: `edit_files`, `run_commands`...
    pub permissions: Vec<(String, String)>,
    pub user_settings: bool,
    /// `None`: the harness default set.
    pub tools_allow: Option<Vec<String>>,
    pub tools_deny: Vec<String>,
    pub skills: Vec<String>,
    pub mcp_servers: Vec<McpLine>,
    pub fallback: Option<String>,
    pub instructions: String,
    /// Validation diagnostics of the catalog about this file (translated by the service).
    pub diagnostics: Vec<String>,
    /// YAML fields the agent sets and its harness ignores (`HarnessKind::supports`).
    pub unsupported: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionProfile {
    ReadOnly,
    ReadPlusTools,
    WriteWorktree,
    WriteHome,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentSetting {
    pub name: String,
    pub harness: String,
    pub model: String,
    pub permissions: PermissionProfile,
    pub scope: Scope,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepoSetting {
    pub name: String,
    pub path: String,
    pub setup: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSettings {
    pub id: ProjectId,
    pub home: String,
    pub repos: Vec<RepoSetting>,
    pub agents: Vec<AgentSetting>,
}
