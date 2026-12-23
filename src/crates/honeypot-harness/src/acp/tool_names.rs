//! Finding the tool of an MCP server behind the name an agent gives it.

use honeypot_core::HONEYPOT_MCP_SERVER;

use crate::SessionSpec;

/// The names of the MCP servers of a session, HoneyPot's own included, longest first: `a_b_c` is
/// tool `c` of server `a_b` before being tool `b_c` of server `a`.
pub(crate) fn server_names(spec: &SessionSpec) -> Vec<String> {
    let mut names: Vec<String> = spec.mcp_servers.iter().map(|s| s.name.clone()).collect();
    names.push(HONEYPOT_MCP_SERVER.to_owned());
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    names
}

/// `mcp__<server>__<tool>` for a name made of a server, a separator and a tool.
pub(crate) fn mcp_tool(name: &str, servers: &[String], separators: &[&str]) -> Option<String> {
    let name = name.strip_prefix("mcp__").unwrap_or(name);
    servers.iter().find_map(|server| {
        let rest = name.strip_prefix(server.as_str())?;
        let tool = separators.iter().find_map(|s| rest.strip_prefix(s))?;
        is_plain(tool).then(|| format!("mcp__{server}__{tool}"))
    })
}

/// A tool name, not a sentence that happens to start like one.
pub(crate) fn is_plain(tool: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    !tool.is_empty() && tool.chars().all(plain)
}

/// Whether a translated name is one of HoneyPot's own tools: those judge what they are asked,
/// so no human is disturbed for them.
pub(crate) fn is_honeypot_tool(tool: &str) -> bool {
    tool.strip_prefix("mcp__")
        .and_then(|rest| rest.strip_prefix(HONEYPOT_MCP_SERVER))
        .and_then(|rest| rest.strip_prefix("__"))
        .is_some_and(is_plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_server_name_wins() {
        let spec = SessionSpec {
            mcp_servers: vec![
                serde_json::from_str(r#"{"name": "a", "command": "x"}"#).unwrap(),
                serde_json::from_str(r#"{"name": "a_b", "command": "x"}"#).unwrap(),
            ],
            ..SessionSpec::default()
        };
        let servers = server_names(&spec);
        let name = |text| mcp_tool(text, &servers, &["__", "_"]);
        assert_eq!(name("a_b_c").as_deref(), Some("mcp__a_b__c"));
        assert_eq!(name("a_c").as_deref(), Some("mcp__a__c"));
        let ours = name("honeypot_ask_human").unwrap();
        assert!(is_honeypot_tool(&ours) && !is_honeypot_tool("mcp__honeypots__x"));
        assert_eq!(name("honeypot_ask; rm -rf x"), None);
        assert_eq!(name("bash"), None);
    }
}
