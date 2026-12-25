//! Tests of the rights of a child and of the wake-up prompt.

use super::wake::{MAX_REPORT_CHARS, wake_text};
use super::*;
use honeypot_config::resolve::ResolvedAgent;

fn agent(harness: &str, tools: serde_json::Value) -> ResolvedAgent {
    serde_json::from_value(serde_json::json!({
        "name": "a", "harness": harness, "skills": [], "permissions": {},
        "mcp_servers": [], "tools": tools,
    }))
    .unwrap()
}

#[test]
fn a_child_never_gets_more_tools_than_its_parent() {
    let parent = agent(
        "claude",
        serde_json::json!({"allow": ["Read", "Grep"], "deny": ["Bash"]}),
    );
    let grant = Grant::of(&parent);

    let mut open = agent("claude", serde_json::json!({}));
    open.fallback = Some(Box::new(agent("codex", serde_json::json!({}))));
    grant.restrict(&mut open);
    assert_eq!(open.tools, parent.tools);
    // Names of another harness mean something else.
    assert!(open.fallback.unwrap().tools.is_empty());

    let mut own = agent(
        "claude",
        serde_json::json!({"allow": ["Read", "Write"], "deny": ["WebFetch"]}),
    );
    grant.restrict(&mut own);
    assert_eq!(own.tools.allow, Some(vec!["Read".to_owned()]));
    assert_eq!(own.tools.denied(), ["Bash", "WebFetch"]);
}

#[test]
fn long_reports_are_shortened_in_the_wake_up() {
    let result = SubAgentResult {
        agent: AgentId::from("dev-2"),
        name: "dev".into(),
        succeeded: true,
        message: Some("é".repeat(MAX_REPORT_CHARS + 1)),
        error: None,
        hand_back: None,
    };
    let text = wake_text(&[], &[result], &[]);
    assert!(text.contains("read_result"));
    assert!(text.contains("dev-2 (succeeded)"));
}
