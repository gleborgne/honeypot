//! What Codex asks before it acts, turned into permission requests, and the answers.

use std::collections::VecDeque;
use std::path::Path;

use honeypot_core::{FOLDER_GRANT, HONEYPOT_MCP_SERVER};
use serde_json::{Value, json};

use super::items;

/// The tool and the input of a permission request.
pub(super) type Question = (String, Value);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Allow,
    Deny,
    /// The turn is being stopped.
    Cancel,
}

/// How the answer is written.
#[derive(Debug, Clone, PartialEq)]
enum Form {
    /// `{decision}`: a command, a patch.
    Decision,
    /// `{permissions}`: the wider access asked for, or nothing.
    Permissions(Value),
    /// `{action}`: a tool of an MCP server.
    Elicitation,
}

/// A request of Codex waiting for its answer. A patch on several files is several questions,
/// asked one after the other: it applies whole or not at all.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Approval {
    pub rpc_id: Value,
    form: Form,
    pub questions: VecDeque<Question>,
}

/// What to do with a request of Codex.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Request {
    Ask(Approval),
    /// Answered at once.
    Reply(Value),
    Unknown,
}

/// Reads a request. `changes`: those of the patch it is about, which it does not repeat.
pub(super) fn read(
    rpc_id: Value,
    method: &str,
    params: &Value,
    changes: &[Value],
    open: bool,
) -> Request {
    let ask = |form: Form, questions: Vec<Question>| {
        Request::Ask(Approval {
            rpc_id,
            form,
            questions: questions.into(),
        })
    };
    match method {
        "item/commandExecution/requestApproval"
            if open
                && !params["command"].is_string()
                && !params["networkApprovalContext"]["host"].is_string() =>
        {
            Request::Reply(Form::Decision.write(Answer::Deny))
        }
        "item/commandExecution/requestApproval" => {
            ask(Form::Decision, vec![command_question(params)])
        }
        "item/fileChange/requestApproval" if open && !known_patch(changes) => {
            Request::Reply(Form::Decision.write(Answer::Deny))
        }
        "item/fileChange/requestApproval" => ask(Form::Decision, patch_questions(params, changes)),
        "item/permissions/requestApproval" => ask(
            Form::Permissions(params["permissions"].clone()),
            vec![(
                "request_permissions".into(),
                json!({"permissions": params["permissions"], "description": params["reason"]}),
            )],
        ),
        "mcpServer/elicitation/request" => {
            let server = &params["serverName"];
            let meta = &params["_meta"];
            if meta["codex_approval_kind"] != "mcp_tool_call" {
                // The server asks the person something: HoneyPot has no screen for it.
                return Request::Reply(Form::Elicitation.write(Answer::Deny));
            }
            if server == HONEYPOT_MCP_SERVER {
                return Request::Reply(Form::Elicitation.write(Answer::Allow));
            }
            let tool = items::mcp_tool(server, &meta["tool_name"]);
            ask(Form::Elicitation, vec![(tool, meta["tool_params"].clone())])
        }
        // The agent has `ask_human` of HoneyPot for that.
        "item/tool/requestUserInput" => Request::Reply(json!({"answers": {}})),
        _ => Request::Unknown,
    }
}

/// Codex supplies absolute paths in the pending file-change item. Without them the engine
/// cannot check what a patch would write in an open sandbox.
fn known_patch(changes: &[Value]) -> bool {
    let absolute = |path: &Value| {
        path.as_str()
            .is_some_and(|path| Path::new(path).is_absolute())
    };
    !changes.is_empty()
        && changes.iter().all(|change| {
            let moved = &change["kind"]["move_path"];
            absolute(&change["path"]) && (moved.is_null() || absolute(moved))
        })
}

fn command_question(params: &Value) -> Question {
    let network = &params["networkApprovalContext"];
    if let Some(host) = network["host"].as_str() {
        let scheme = network["protocol"].as_str().unwrap_or("https");
        return (
            "WebFetch".into(),
            json!({"url": format!("{scheme}://{host}"), "description": params["reason"],
                "for_command": params["command"]}),
        );
    }
    if params["command"].as_str().is_none() {
        return ("shell".into(), json!({"description": params["reason"]}));
    }
    let (tool, input) = items::command(params);
    (tool.into(), input)
}

fn patch_questions(params: &Value, changes: &[Value]) -> Vec<Question> {
    let mut questions: Vec<Question> = Vec::new();
    for change in changes {
        let (tool, input) = items::file_change(change);
        questions.push((tool.into(), input));
        if let Some(path) = change["kind"]["move_path"].as_str() {
            questions.push(("Write".into(), json!({"file_path": path})));
        }
    }
    // The "yes" to the patch then covers a whole folder until the end of the session.
    if let Some(root) = params["grantRoot"].as_str() {
        questions.push((
            FOLDER_GRANT.into(),
            json!({"path": root, "until": "the end of the session"}),
        ));
    }
    if questions.is_empty() {
        // A patch nobody described: no rule can speak for it, so the person is asked.
        questions.push((
            "apply_patch".into(),
            json!({"description": params["reason"]}),
        ));
    }
    questions
}

impl Approval {
    pub fn write(&self, answer: Answer) -> Value {
        self.form.write(answer)
    }
}

impl Form {
    fn write(&self, answer: Answer) -> Value {
        let word = match answer {
            Answer::Allow => "accept",
            Answer::Deny => "decline",
            Answer::Cancel => "cancel",
        };
        match self {
            Self::Decision => json!({"decision": word}),
            Self::Elicitation => json!({"action": word, "content": null, "_meta": null}),
            Self::Permissions(asked) => {
                let granted = if answer == Answer::Allow {
                    asked.clone()
                } else {
                    json!({})
                };
                json!({"permissions": granted, "scope": "turn"})
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(method: &str, params: Value, changes: &[Value]) -> Approval {
        match read(json!(0), method, &params, changes, false) {
            Request::Ask(approval) => approval,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_command_is_asked_without_its_shell() {
        let method = "item/commandExecution/requestApproval";
        let approval = asked(
            method,
            json!({"command": "bash -lc 'git push'", "reason": "Publish?"}),
            &[],
        );
        assert_eq!(
            approval.questions,
            [(
                "Bash".to_owned(),
                json!({"command": "git push", "description": "Publish?"})
            )]
        );
        assert_eq!(approval.write(Answer::Allow), json!({"decision": "accept"}));
        assert_eq!(approval.write(Answer::Deny), json!({"decision": "decline"}));

        let network = asked(
            method,
            json!({"command": "curl x", "networkApprovalContext": {"host": "a.com", "protocol": "https"}}),
            &[],
        );
        assert_eq!(network.questions[0].0, "WebFetch");
        assert_eq!(network.questions[0].1["url"], "https://a.com");
        assert_eq!(asked(method, json!({}), &[]).questions[0].0, "shell");
    }

    #[test]
    fn every_file_of_a_patch_is_asked() {
        let method = "item/fileChange/requestApproval";
        let changes = [
            json!({"path": "a", "kind": {"type": "add"}, "diff": "x"}),
            json!({"path": "b", "kind": {"type": "update", "move_path": "c"}, "diff": ""}),
        ];
        let approval = asked(method, json!({"grantRoot": "/r"}), &changes);
        let mut questions = approval.questions;
        // The folder is not one more file: the answer lasts, and says so.
        let (tool, input) = questions.pop_back().unwrap();
        assert_eq!(
            (tool.as_str(), &input["path"]),
            (FOLDER_GRANT, &json!("/r"))
        );
        assert_eq!(input["until"], "the end of the session");
        let paths: Vec<(&str, &str)> = questions
            .iter()
            .map(|(tool, input)| (tool.as_str(), input["file_path"].as_str().unwrap()))
            .collect();
        assert_eq!(paths, [("Write", "a"), ("Edit", "b"), ("Write", "c")]);
        assert_eq!(asked(method, json!({}), &[]).questions[0].0, "apply_patch");
    }

    #[test]
    fn a_wider_access_is_given_for_the_turn_only() {
        let approval = asked(
            "item/permissions/requestApproval",
            json!({"permissions": {"network": {"enabled": true}}}),
            &[],
        );
        assert_eq!(
            approval.write(Answer::Allow),
            json!({"permissions": {"network": {"enabled": true}}, "scope": "turn"})
        );
        assert_eq!(
            approval.write(Answer::Deny),
            json!({"permissions": {}, "scope": "turn"})
        );
    }

    #[test]
    fn the_tools_of_honeypot_are_never_asked() {
        let request = |server: &str, kind: &str| {
            let params = json!({"serverName": server, "_meta": {
                "codex_approval_kind": kind, "tool_name": "t", "tool_params": {"a": 1}}});
            read(
                json!(1),
                "mcpServer/elicitation/request",
                &params,
                &[],
                false,
            )
        };
        let action = |r: Request| match r {
            Request::Reply(value) => value["action"].as_str().map(str::to_owned),
            _ => None,
        };
        assert_eq!(
            action(request("honeypot", "mcp_tool_call")).as_deref(),
            Some("accept")
        );
        // A question to the person, whoever asks it.
        assert_eq!(
            action(request("honeypot", "other")).as_deref(),
            Some("decline")
        );
        let Request::Ask(other) = request("files", "mcp_tool_call") else {
            panic!("not asked");
        };
        assert_eq!(
            other.questions,
            [("mcp__files__t".to_owned(), json!({"a": 1}))]
        );
        assert_eq!(
            read(json!(1), "x/y", &json!({}), &[], false),
            Request::Unknown
        );
    }
}
