//! What an agent may use besides its prompt (spec §5): extra MCP servers, skills and the
//! built-in tool set. Harness-neutral: the agent YAML says *what*, each connector of
//! `honeypot-harness` says *how* for its harness, and [`HarnessKind::supports`] tells which
//! harness can honour which option (used by `honeypot validate` to warn).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::HarnessKind;

/// Name of HoneyPot's own MCP server: always plugged in, reserved.
pub const HONEYPOT_MCP_SERVER: &str = "honeypot";

/// The tool name of a request to write anywhere in a folder (`path`) until the end of the
/// session: a "yes" to it covers every file the agent will write there, not one of them.
pub const FOLDER_GRANT: &str = "WriteFolder";

/// How HoneyPot reaches an MCP server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpTransport {
    /// A local process spoken to on stdin/stdout (`command`, `args`, `env`).
    #[default]
    Stdio,
    /// Streamable HTTP (`url`, `headers`).
    Http,
    /// Server-sent events, the older remote transport (`url`, `headers`).
    Sse,
}

impl McpTransport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Http => "http",
            Self::Sse => "sse",
        }
    }
}

/// One extra MCP server of an agent (`mcp_servers:` of the agent YAML).
///
/// ```yaml
/// mcp_servers:
///   - name: github
///     type: http                       # stdio (default) | http | sse
///     url: https://api.githubcopilot.com/mcp/
///     headers: { Authorization: "Bearer ${GITHUB_TOKEN}" }
///   - name: files
///     command: npx                      # stdio
///     args: ["-y", "@modelcontextprotocol/server-filesystem", "."]
///     env: { LOG_LEVEL: warn }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    /// Server name; tools show up as `mcp__<name>__<tool>`. `honeypot` is reserved.
    pub name: String,
    #[serde(default, rename = "type")]
    pub transport: McpTransport,
    /// `stdio`: program to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// `stdio`: arguments of `command`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// `stdio`: environment variables of the process.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// `http` / `sse`: server URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// `http` / `sse`: HTTP headers sent with each request.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
}

/// Which built-in tools of the harness are **available** to the agent (`tools:` of the agent
/// YAML). Availability only: whether a call needs approval stays the job of the permission
/// policy. HoneyPot's own MCP tools are never removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolSelection {
    /// The only built-in tools available (harness names, e.g. `Read`, `Bash`). Unset: the
    /// harness's default set. An empty list: no built-in tool at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
    /// Tools removed from the agent's context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny: Option<Vec<String>>,
}

impl ToolSelection {
    /// Nothing is restricted.
    pub fn is_empty(&self) -> bool {
        self.allow.is_none() && self.deny.as_ref().is_none_or(Vec::is_empty)
    }

    /// Applies `other` on top of `self`: each field set in `other` wins (same rule as the
    /// permission policy overlays).
    #[must_use]
    pub fn overlay(&self, other: &Self) -> Self {
        Self {
            allow: other.allow.clone().or_else(|| self.allow.clone()),
            deny: other.deny.clone().or_else(|| self.deny.clone()),
        }
    }

    /// The deny list (empty when unset).
    pub fn denied(&self) -> &[String] {
        self.deny.as_deref().unwrap_or_default()
    }
}

/// True when a deny entry would hide HoneyPot's own MCP tools (`mcp__honeypot__*`): `*`,
/// `mcp__*`, `mcp__honeypot…`, or a prefix wildcard covering them. `honeypot validate`
/// rejects such entries and connectors drop them.
pub fn hides_honeypot_tools(entry: &str) -> bool {
    let entry = entry.trim();
    let prefix = format!("mcp__{HONEYPOT_MCP_SERVER}");
    entry == "*"
        || entry.starts_with(&prefix)
        || entry
            .strip_suffix('*')
            .is_some_and(|head| prefix.starts_with(head))
}

/// An agent option whose support depends on the harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentOption {
    /// `mcp_servers`.
    McpServers,
    /// `skills`.
    Skills,
    /// `tools.allow`.
    ToolsAllow,
    /// `tools.deny`.
    ToolsDeny,
    /// `user_settings: false`.
    NoUserSettings,
}

impl AgentOption {
    /// The YAML field, as written in an agent file.
    pub fn field(self) -> &'static str {
        match self {
            Self::McpServers => "mcp_servers",
            Self::Skills => "skills",
            Self::ToolsAllow => "tools.allow",
            Self::ToolsDeny => "tools.deny",
            Self::NoUserSettings => "user_settings",
        }
    }
}

impl HarnessKind {
    /// Whether the connector of this harness honours `option` (support table in
    /// `honeypot-harness` and spec §6). The fake harness accepts everything (it plays a
    /// script).
    pub fn supports(self, option: AgentOption) -> bool {
        match self {
            Self::Claude | Self::Fake => true,
            // MCP servers go in the config of the conversation; a few built-in tools can be
            // turned off there too ([`codex_tool_switch`]). Codex has no allow list, finds
            // skills only from its cwd / home folder, and keeps its settings and login in
            // the same `CODEX_HOME`.
            Self::Codex => matches!(option, AgentOption::McpServers | AgentOption::ToolsDeny),
            // MCP servers go through ACP `session/new`; the built-in tools are the explicit
            // list of the agent definition HoneyPot writes. Skills and user settings are
            // not handled.
            Self::Antigravity => matches!(
                option,
                AgentOption::McpServers | AgentOption::ToolsAllow | AgentOption::ToolsDeny
            ),
            // Tools and skills go in the settings or the flags given at start. Both read the
            // person's own settings, with the login, whatever HoneyPot does.
            Self::Opencode | Self::Pi => option != AgentOption::NoUserSettings,
            // The protocol only carries MCP servers.
            Self::Acp => option == AgentOption::McpServers,
        }
    }

    /// Whether the concierge can run on this harness. It reads untrusted text, so it has no
    /// built-in tool (spec §17): Antigravity does not start without one, HoneyPot cannot take
    /// them away from an ACP agent, and Codex keeps some with the MCP servers of the person.
    pub fn runs_concierge(self) -> bool {
        !matches!(self, Self::Antigravity | Self::Acp | Self::Codex)
    }
}

/// The built-in tools HoneyPot can give an Antigravity agent. None of them delegates to
/// another agent; a name `agy` does not know makes every turn fail, so no other is emitted.
pub const ANTIGRAVITY_TOOLS: [&str; 5] = [
    "read_file",
    "write_file",
    "edit_file",
    "run_command",
    "generate_image",
];

/// The Antigravity name of a tool of `tools.allow` / `tools.deny`, if it is one of
/// [`ANTIGRAVITY_TOOLS`]. Claude Code names are accepted too.
pub fn antigravity_tool(tool: &str) -> Option<&'static str> {
    let name = match tool.trim() {
        "Read" => "read_file",
        "Write" => "write_file",
        "Edit" => "edit_file",
        "Bash" | "shell" => "run_command",
        other => other,
    };
    ANTIGRAVITY_TOOLS.into_iter().find(|t| *t == name)
}

/// True for a `tools.deny` entry Antigravity cannot honour: a tool of an MCP server (they
/// are inherited whole) or a rule on a tool's arguments (`Bash(rm *)`). Any other name is
/// either removed or not available in the first place.
pub fn antigravity_deny_unsupported(entry: &str) -> bool {
    let entry = entry.trim();
    !hides_honeypot_tools(entry) && (entry.starts_with("mcp__") || entry.contains('('))
}

/// The built-in tools of OpenCode that HoneyPot names in its settings. Its `task` (another
/// agent) and `question` (a dialog HoneyPot cannot show) are never given.
pub const OPENCODE_TOOLS: [&str; 12] = [
    "read",
    "edit",
    "write",
    "apply_patch",
    "bash",
    "grep",
    "glob",
    "list",
    "lsp",
    "webfetch",
    "websearch",
    "codesearch",
];

/// The OpenCode name of a tool of `tools.allow` / `tools.deny`. Claude Code names are accepted
/// too.
pub fn opencode_tool(tool: &str) -> &str {
    match tool.trim() {
        "Read" => "read",
        "Write" => "write",
        "Edit" | "MultiEdit" => "edit",
        "Bash" | "PowerShell" | "shell" => "bash",
        "Grep" => "grep",
        "Glob" => "glob",
        "LS" => "list",
        "WebFetch" => "webfetch",
        "WebSearch" => "websearch",
        "Skill" => "skill",
        other => other,
    }
}

/// The Pi name of a tool of `tools.allow` / `tools.deny`. Claude Code names are accepted too.
pub fn pi_tool(tool: &str) -> &str {
    match tool.trim() {
        "Read" => "read",
        "Write" => "write",
        "Edit" | "MultiEdit" => "edit",
        "Bash" | "PowerShell" | "shell" => "bash",
        "Grep" => "grep",
        "Glob" => "find",
        "LS" => "ls",
        other => other,
    }
}

/// The Codex config override (`key=value`, TOML value) that removes a built-in tool named in
/// `tools.deny`, if Codex has one. Codex has no generic tool deny list, only these switches
/// (<https://developers.openai.com/codex/config-reference>): `web_search = "disabled"`
/// removes web search, `features.shell_tool = false` the shell tool,
/// `features.view_image = false` the image viewer. Claude Code names are accepted too.
pub fn codex_tool_switch(tool: &str) -> Option<&'static str> {
    match tool.trim() {
        "WebSearch" | "web_search" => Some("web_search=\"disabled\""),
        "Bash" | "shell" | "shell_tool" => Some("features.shell_tool=false"),
        "view_image" => Some("features.view_image=false"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_rightmost_wins_field_by_field() {
        let base = ToolSelection {
            allow: Some(vec!["Read".into()]),
            deny: Some(vec!["WebFetch".into()]),
        };
        let over = ToolSelection {
            allow: None,
            deny: Some(vec![]),
        };
        let merged = base.overlay(&over);
        assert_eq!(merged.allow, Some(vec!["Read".into()]));
        assert_eq!(merged.deny, Some(vec![]));
    }

    #[test]
    fn honeypot_tools_cannot_be_hidden() {
        for entry in [
            "*",
            "mcp__*",
            "mcp__h*",
            "mcp__honeypot",
            "mcp__honeypot__write_artifact",
        ] {
            assert!(hides_honeypot_tools(entry), "{entry}");
        }
        for entry in ["WebFetch", "mcp__github", "mcp__github__*", "Bash(rm *)"] {
            assert!(!hides_honeypot_tools(entry), "{entry}");
        }
    }

    #[test]
    fn antigravity_support_is_limited() {
        let kind = HarnessKind::Antigravity;
        for option in [
            AgentOption::McpServers,
            AgentOption::ToolsAllow,
            AgentOption::ToolsDeny,
        ] {
            assert!(kind.supports(option), "{option:?}");
        }
        assert!(!kind.supports(AgentOption::Skills));
        assert!(!kind.supports(AgentOption::NoUserSettings));
        assert!(!kind.runs_concierge() && HarnessKind::Claude.runs_concierge());
        // It only takes a list of tools to leave out.
        assert!(!HarnessKind::Codex.runs_concierge());

        assert_eq!(antigravity_tool("Bash"), Some("run_command"));
        assert_eq!(antigravity_tool("edit_file"), Some("edit_file"));
        assert_eq!(antigravity_tool("create_file"), None);
        assert!(antigravity_deny_unsupported("mcp__github"));
        assert!(antigravity_deny_unsupported("Bash(rm *)"));
        assert!(!antigravity_deny_unsupported("WebFetch"));
        assert!(!antigravity_deny_unsupported("mcp__*"));
    }

    #[test]
    fn claude_names_are_understood_by_opencode_and_pi() {
        assert_eq!((opencode_tool("Bash"), pi_tool("Bash")), ("bash", "bash"));
        assert_eq!((opencode_tool("LS"), pi_tool("LS")), ("list", "ls"));
        assert_eq!(pi_tool("codemode"), "codemode");
        assert!(HarnessKind::Pi.supports(AgentOption::Skills));
        assert!(!HarnessKind::Opencode.supports(AgentOption::NoUserSettings));
        assert!(HarnessKind::Acp.supports(AgentOption::McpServers));
        assert!(!HarnessKind::Acp.supports(AgentOption::ToolsDeny));
    }

    #[test]
    fn mcp_server_defaults_to_stdio() {
        let s: McpServer = serde_json::from_str(r#"{"name":"x","command":"y"}"#).unwrap();
        assert_eq!(s.transport, McpTransport::Stdio);
        assert!(serde_json::from_str::<McpServer>(r#"{"name":"x","cmd":"y"}"#).is_err());
    }
}
