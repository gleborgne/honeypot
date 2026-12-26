//! Tests of tool names and request parsing.

use super::*;

#[test]
fn tool_names_accept_mcp_prefixes() {
    assert_eq!(engine_tool_name("write_artifact"), Some("write_artifact"));
    assert_eq!(
        engine_tool_name("mcp__honeypot__complete_step"),
        Some("complete_step")
    );
    assert_eq!(engine_tool_name("Bash"), None);
}

#[test]
fn requests_parse_from_name_and_arguments() {
    let r = ToolRequest::from_call(
        "write_artifact",
        serde_json::json!({"name": "plan.md", "content": "x"}),
    )
    .unwrap();
    assert_eq!(
        r,
        ToolRequest::WriteArtifact {
            name: "plan.md".into(),
            content: Some("x".into()),
            path: None
        }
    );
    assert_eq!(
        ToolRequest::from_call("list_agents", serde_json::Value::Null).unwrap(),
        ToolRequest::ListAgents { models_of: None }
    );
    let err = ToolRequest::from_call("spawn_agent", serde_json::json!({})).unwrap_err();
    assert_eq!(err.code, ToolErrorCode::InvalidInput);
    // Round trip of a response.
    let json = serde_json::to_value(ToolResponse::Spawned {
        agent: AgentId::from("dev-2"),
        existing: false,
        worktree: None,
        branch: None,
        warning: None,
    })
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!({"type": "spawned", "agent": "dev-2"})
    );
}

#[test]
fn a_criterion_given_by_its_number_takes_the_text_of_the_task() {
    let criteria = ["Fast".to_owned(), "Tested".to_owned()];
    let mut said = CriterionVerdict {
        id: Some(2),
        criterion: String::new(),
        met: true,
        comment: None,
        points: Vec::new(),
    };
    said.named_by(&criteria).unwrap();
    assert_eq!(said.criterion, "Tested");
    for unknown in [0, 3] {
        said.id = Some(unknown);
        assert_eq!(
            said.named_by(&criteria).unwrap_err().code,
            ToolErrorCode::InvalidInput
        );
    }
    // Free text, as before.
    said.id = None;
    said.named_by(&criteria).unwrap();
    assert_eq!(said.criterion, "Tested");
}
