//! Agents HoneyPot does not know in advance: what they declare, the options they offer, and the
//! order in which they speak of a tool call.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex, split};

use super::{AcpOptions, AcpSession, ResumeMethod};
use crate::{ContextUse, HarnessError, HarnessEvent, HarnessSession, SessionSpec};

type Log = Arc<Mutex<Vec<Value>>>;

/// What the agent answers to the requests that open a session, and says during a turn.
#[derive(Clone, Default)]
struct Agent {
    capabilities: Value,
    opened: Value,
    /// Sent one after the other when a prompt comes, before the end of the turn.
    turn: Vec<Value>,
}

async fn connect(
    agent: Agent,
    spec: SessionSpec,
    options: AcpOptions,
) -> Result<(AcpSession, Log), HarnessError> {
    let (ours, theirs) = duplex(64 * 1024);
    let (reader, writer) = split(ours);
    let (agent_reader, mut agent_writer) = split(theirs);
    let log = Log::default();
    let record = log.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(agent_reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let message: Value = serde_json::from_str(&line).expect("JSON");
            record.lock().unwrap().push(message.clone());
            let mut out = Vec::new();
            let result = match message["method"].as_str() {
                Some("initialize") => {
                    json!({"protocolVersion": 1, "agentCapabilities": agent.capabilities})
                }
                Some("session/new") => {
                    let mut opened = agent.opened.clone();
                    opened["sessionId"] = json!("s1");
                    opened
                }
                Some("session/resume" | "session/load") => agent.opened.clone(),
                Some("session/prompt") => {
                    out.clone_from(&agent.turn);
                    json!({"stopReason": "end_turn"})
                }
                _ => json!({}),
            };
            if message["method"].is_string() && !message["id"].is_null() {
                out.push(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
            }
            for value in out {
                let line = format!("{value}\n");
                if agent_writer.write_all(line.as_bytes()).await.is_err() {
                    return;
                }
            }
        }
    });
    let session = AcpSession::connect_with(reader, writer, None, &spec, options).await?;
    Ok((session, log))
}

fn update(update: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": "session/update",
        "params": {"sessionId": "s1", "update": update}})
}

/// The events of a turn. A permission request ends the list, as nothing follows its answer.
async fn turn(agent: Agent, options: AcpOptions) -> Vec<HarnessEvent> {
    let (mut session, _log) = connect(agent, SessionSpec::default(), options)
        .await
        .expect("connect");
    session.send("go".into()).await.expect("send");
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(5), session.next_event())
        .await
        .expect("timeout")
    {
        events.push(event);
    }
    events
}

fn calls(log: &Log, method: &str) -> Vec<Value> {
    let log = log.lock().unwrap();
    let of = log.iter().filter(|m| m["method"] == method);
    of.map(|m| m["params"].clone()).collect()
}

#[tokio::test]
async fn an_agent_without_mcp_over_http_is_refused() {
    let spec = SessionSpec {
        mcp_config: Some(json!({"mcpServers": {
            "honeypot": {"type": "http", "url": "http://h"}}})),
        ..SessionSpec::default()
    };
    let options = AcpOptions {
        needs_http_mcp: true,
        ..AcpOptions::default()
    };
    let refused = connect(Agent::default(), spec.clone(), options.clone()).await;
    assert!(matches!(refused, Err(HarnessError::Unsupported(_))));

    let able = Agent {
        capabilities: json!({"mcpCapabilities": {"http": true}}),
        ..Agent::default()
    };
    assert!(connect(able, spec, options).await.is_ok());
}

#[tokio::test]
async fn a_session_resumes_the_way_the_agent_declares() {
    let ways = [
        (
            json!({"loadSession": true, "sessionCapabilities": {"resume": {}}}),
            Some("session/resume"),
        ),
        (json!({"loadSession": true}), Some("session/load")),
        (json!({}), None),
    ];
    for (capabilities, expected) in ways {
        let agent = Agent {
            capabilities,
            ..Agent::default()
        };
        let spec = SessionSpec {
            resume: Some("old".into()),
            ..SessionSpec::default()
        };
        let options = AcpOptions {
            resume: ResumeMethod::Declared,
            ..AcpOptions::default()
        };
        match (connect(agent, spec, options).await, expected) {
            (Ok((_session, log)), Some(method)) => {
                assert_eq!(calls(&log, method)[0]["sessionId"], "old");
            }
            (Err(HarnessError::Unsupported(_)), None) => {}
            (other, _) => panic!("{expected:?}: {:?}", other.err()),
        }
    }
}

#[tokio::test]
async fn the_model_and_the_effort_go_to_the_options_offered() {
    let agent = Agent {
        opened: json!({"configOptions": [
            {"id": "llm", "category": "model", "options": [{"value": "big"}]},
            {"id": "depth", "category": "thought_level", "options": [{"value": "high"}]}]}),
        ..Agent::default()
    };
    let choose = |effort: &str| AcpOptions {
        model: Some("big".into()),
        effort: Some(effort.into()),
        ..AcpOptions::default()
    };
    let spec = SessionSpec::default();
    let (_session, log) = connect(agent.clone(), spec.clone(), choose("high"))
        .await
        .expect("connect");
    let model = json!({"sessionId": "s1", "configId": "llm", "value": "big"});
    let effort = json!({"sessionId": "s1", "configId": "depth", "value": "high"});
    assert_eq!(
        calls(&log, "session/set_config_option"),
        [model.clone(), effort]
    );

    // An effort the agent does not have is left out.
    let (_session, log) = connect(agent, spec.clone(), choose("max"))
        .await
        .expect("connect");
    assert_eq!(calls(&log, "session/set_config_option"), [model]);

    // An older agent has a request for the model.
    let older = Agent {
        opened: json!({"models": {"availableModels": []}}),
        ..Agent::default()
    };
    let (_session, log) = connect(older, spec.clone(), choose("high"))
        .await
        .expect("connect");
    assert_eq!(calls(&log, "session/set_model")[0]["modelId"], "big");

    // An agent with no choice would run on another model.
    let refused = connect(Agent::default(), spec, choose("high")).await;
    assert!(matches!(refused, Err(HarnessError::Unsupported(_))));
}

#[tokio::test]
async fn a_call_is_told_once_with_the_input_that_comes_late() {
    let agent = Agent {
        turn: vec![
            update(
                json!({"sessionUpdate": "tool_call", "toolCallId": "c", "title": "bash",
                "status": "pending", "rawInput": {"cwd": "/w"}}),
            ),
            update(
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "c",
                "status": "in_progress", "rawInput": {"command": "ls"}}),
            ),
            update(
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "c",
                "status": "completed", "rawOutput": "a.txt"}),
            ),
            update(json!({"sessionUpdate": "usage_update", "used": 120, "size": 1000})),
        ],
        ..Agent::default()
    };
    let options = AcpOptions {
        late_input: true,
        ..AcpOptions::default()
    };
    let events = turn(agent, options).await;
    let told = HarnessEvent::ToolCall {
        id: "c".into(),
        name: "bash".into(),
        input: json!({"cwd": "/w", "command": "ls"}),
    };
    assert_eq!(events[1], told);
    assert!(matches!(events[2], HarnessEvent::ToolResult { .. }));
    let context = ContextUse {
        tokens: Some(120),
        window: Some(1000),
    };
    assert_eq!(events[3], HarnessEvent::ContextUse { context });
    assert_eq!(events.len(), 5, "{events:?}");
}

#[tokio::test]
async fn a_permission_may_come_before_the_call() {
    let agent = Agent {
        turn: vec![
            json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission",
        "params": {"sessionId": "s1",
            "toolCall": {"toolCallId": "c", "title": "bash", "rawInput": {"command": "ls"}},
            "options": [{"optionId": "y", "kind": "allow_once"}]}}),
        ],
        ..Agent::default()
    };
    let events = turn(agent, AcpOptions::default()).await;
    let input = json!({"command": "ls"});
    assert_eq!(
        events[1..],
        [
            HarnessEvent::ToolCall {
                id: "c".into(),
                name: "bash".into(),
                input: input.clone(),
            },
            HarnessEvent::PermissionRequested {
                request_id: "7".into(),
                tool: "bash".into(),
                input,
            },
        ]
    );
}
