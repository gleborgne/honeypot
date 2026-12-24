//! Tests of the conversions and of the shapes the MCP server returns.

use honeypot_mcp::{PermissionDecision as McpDecision, Role as McpRole};

use crate::tools::{Role, ToolError, ToolErrorCode};

use super::*;

#[test]
fn errors_round_trip_their_kind() {
    let cases = [
        (ToolErrorCode::NotFound, ToolErrorCode::NotFound),
        (ToolErrorCode::Forbidden, ToolErrorCode::Forbidden),
        (ToolErrorCode::InvalidInput, ToolErrorCode::InvalidInput),
        (ToolErrorCode::Refused, ToolErrorCode::Internal),
        (ToolErrorCode::Internal, ToolErrorCode::Internal),
    ];
    for (code, back) in cases {
        let mcp = to_mcp_error(ToolError::new(code, "boom"));
        assert!(mcp.to_string().contains("boom"));
        assert_eq!(from_mcp_error(&mcp).code, back);
    }
}

#[test]
fn identity_and_roles() {
    let identity = CallerIdentity {
        project: "p".into(),
        execution: "e1".into(),
        task: None,
        step: Some("s".into()),
        agent: "dev-1".into(),
        role: McpRole::Agent,
        hidden: Vec::new(),
    };
    let caller = caller_of(&identity);
    assert_eq!(caller.execution.as_str(), "e1");
    assert_eq!(caller.agent.as_str(), "dev-1");
    assert_eq!(mcp_role(Role::Supervisor), McpRole::Supervisor);
    assert_eq!(mcp_role(Role::SubAgent), McpRole::Agent);
}

#[test]
fn permission_decisions_have_claude_shape() {
    let allow = McpDecision::Allow {
        updated_input: serde_json::json!({"command": "ls"}),
    };
    assert_eq!(
        serde_json::to_value(allow).unwrap_or_default(),
        serde_json::json!({"behavior": "allow", "updatedInput": {"command": "ls"}})
    );
    let deny = McpDecision::Deny {
        message: PERMISSION_DENIED_MESSAGE.into(),
        interrupt: None,
    };
    assert_eq!(
        serde_json::to_value(deny).unwrap_or_default(),
        serde_json::json!({"behavior": "deny", "message": PERMISSION_DENIED_MESSAGE})
    );
}
