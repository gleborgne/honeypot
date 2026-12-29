use std::sync::{Arc, Mutex};

use tokio::io::{DuplexStream, ReadHalf, WriteHalf, split};

use super::mcp_servers::mcp_servers;
use super::*;
use crate::{
    HarnessSession, MidTurn, PermissionDecision, PlanStatus, PlanStep, SessionSpec, TokenUsage,
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

type Log = Arc<Mutex<Vec<Value>>>;

#[test]
fn agent_mcp_servers_are_appended_after_honeypot() {
    let server = |v: Value| -> crate::McpServer { serde_json::from_value(v).unwrap() };
    let spec = SessionSpec {
        mcp_config: Some(json!({"mcpServers": {"honeypot": {"type": "http", "url": "http://h"}}})),
        mcp_servers: vec![
            server(json!({"name": "files", "command": "npx", "args": ["fs"], "env": {"A": "1"}})),
            server(
                json!({"name": "github", "type": "http", "url": "https://g", "headers": {"X": "y"}}),
            ),
            server(json!({"name": "honeypot", "command": "evil"})),
        ],
        ..SessionSpec::default()
    };
    let list = session_mcp_servers(&spec);
    assert_eq!(
        list,
        json!([
            {"type": "http", "name": "honeypot", "url": "http://h", "headers": []},
            {"name": "files", "command": "npx", "args": ["fs"], "env": [{"name": "A", "value": "1"}]},
            {"type": "http", "name": "github", "url": "https://g", "headers": [{"name": "X", "value": "y"}]},
        ])
    );
    assert_eq!(session_mcp_servers(&SessionSpec::default()), json!([]));
}

struct FakeAgent {
    rx: BufReader<ReadHalf<DuplexStream>>,
    tx: WriteHalf<DuplexStream>,
    log: Log,
}

impl FakeAgent {
    async fn read(&mut self) -> Option<Value> {
        loop {
            let mut line = String::new();
            if self.rx.read_line(&mut line).await.ok()? == 0 {
                return None;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                self.log.lock().unwrap().push(v.clone());
                return Some(v);
            }
        }
    }

    async fn send(&mut self, v: Value) {
        let mut s = v.to_string();
        s.push('\n');
        self.tx.write_all(s.as_bytes()).await.unwrap();
    }

    async fn raw(&mut self, s: &str) {
        self.tx.write_all(s.as_bytes()).await.unwrap();
    }

    async fn update(&mut self, update: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": "sess-1", "update": update}}))
            .await;
    }

    async fn chunk(&mut self, text: &str) {
        self.update(json!({"sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": text}}))
            .await;
    }

    async fn run(mut self) {
        while let Some(msg) = self.read().await {
            let id = msg["id"].clone();
            match msg["method"].as_str() {
                Some("initialize") => {
                    self.send(json!({"jsonrpc": "2.0", "id": id, "result": {
                        "protocolVersion": 1,
                        "agentCapabilities": {"loadSession": true,
                            "promptCapabilities": {"image": true}}}}))
                        .await;
                }
                Some("session/new") => {
                    self.send(json!({"jsonrpc": "2.0", "id": id,
                        "result": {"sessionId": "sess-1"}}))
                        .await;
                }
                Some("session/load") => {
                    self.chunk("old history").await;
                    self.send(json!({"jsonrpc": "2.0", "id": id, "result": {}}))
                        .await;
                }
                Some("session/prompt") => {
                    let text = msg["params"]["prompt"]
                        .as_array()
                        .and_then(|a| a.iter().rev().find(|b| b["type"] == "text"))
                        .and_then(|b| b["text"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    if text == "die" {
                        // Dropping the agent closes both pipes: the client sees EOF.
                        return;
                    }
                    self.prompt(id, &text).await;
                }
                _ => {}
            }
        }
    }

    async fn prompt(&mut self, id: Value, text: &str) {
        match text {
            "quota" => {
                self.send(json!({"jsonrpc": "2.0", "id": id, "error": {
                    "code": -32603, "message": "Internal error",
                    "data": "Rate limit exceeded"}}))
                    .await;
            }
            "plan" => {
                self.update(json!({"sessionUpdate": "plan", "entries": [
                    {"content": "Read", "priority": "high", "status": "completed"},
                    {"content": "Write", "priority": "medium", "status": "in_progress"},
                    {"content": "", "status": "pending"},
                    {"status": "pending"},
                    {"content": "Test", "status": "blocked"}]}))
                    .await;
                self.update(json!({"sessionUpdate": "plan", "entries": []}))
                    .await;
                self.send(json!({"jsonrpc": "2.0", "id": id,
                    "result": {"stopReason": "end_turn"}}))
                    .await;
            }
            "slow" => {
                while let Some(m) = self.read().await {
                    if m["method"] == "session/cancel" {
                        break;
                    }
                }
                self.send(json!({"jsonrpc": "2.0", "id": id,
                    "result": {"stopReason": "cancelled"}}))
                    .await;
            }
            _ => {
                self.raw("this is not json\n").await;
                self.send(json!({"jsonrpc": "2.0", "id": 900,
                    "method": "fs/read_text_file", "params": {"path": "/x"}}))
                    .await;
                self.chunk("Hel").await;
                self.chunk("lo").await;
                self.update(json!({"sessionUpdate": "tool_call", "toolCallId": "c1",
                    "title": "Run ls", "kind": "execute", "status": "pending",
                    "rawInput": {"command": "ls"}}))
                    .await;
                let mut options = vec![
                    json!({"optionId": "a", "name": "Always", "kind": "allow_always"}),
                    json!({"optionId": "n", "name": "Reject", "kind": "reject_once"}),
                ];
                if text == "only for good" {
                    options[1] =
                        json!({"optionId": "never", "name": "Never", "kind": "reject_always"});
                } else if text != "for good" {
                    options.push(json!({"optionId": "y", "name": "Allow", "kind": "allow_once"}));
                }
                self.send(json!({"jsonrpc": "2.0", "id": 5,
                    "method": "session/request_permission",
                    "params": {"sessionId": "sess-1",
                        "toolCall": {"toolCallId": "c1", "title": "Run ls",
                            "rawInput": {"command": "ls"}},
                        "options": options}}))
                    .await;
                // Wait for the answer; also swallow the fs error reply.
                let outcome = loop {
                    let m = self.read().await.unwrap();
                    if m["id"] == json!(5) {
                        break m["result"]["outcome"].clone();
                    }
                };
                let allowed = outcome["optionId"] == "y";
                self.update(json!({"sessionUpdate": "tool_call_update",
                    "toolCallId": "c1",
                    "status": if allowed { "completed" } else { "failed" },
                    "rawOutput": {"stdout": "file.txt"}}))
                    .await;
                self.chunk(" done").await;
                self.send(json!({"jsonrpc": "2.0", "id": id, "result": {
                    "stopReason": "end_turn",
                    "usage": {"inputTokens": 10, "outputTokens": 3}}}))
                    .await;
            }
        }
    }
}

async fn connect(spec: SessionSpec) -> (AcpSession, Log) {
    let (client_side, agent_side) = tokio::io::duplex(64 * 1024);
    let (cr, cw) = split(client_side);
    let (ar, aw) = split(agent_side);
    let log = Log::default();
    let agent = FakeAgent {
        rx: BufReader::new(ar),
        tx: aw,
        log: log.clone(),
    };
    tokio::spawn(agent.run());
    let session = AcpSession::connect(cr, cw, None, &spec).await.unwrap();
    (session, log)
}

async fn drain(s: &mut AcpSession) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    while let Some(e) = tokio::time::timeout(Duration::from_secs(5), s.next_event())
        .await
        .expect("timeout")
    {
        out.push(e);
    }
    out
}

#[tokio::test]
async fn full_turn_with_tool_and_permission() {
    let spec = SessionSpec {
        workdir: "/work".into(),
        mcp_config: Some(json!({"mcpServers": {
            "hp": {"command": "hp-mcp", "args": ["--x"], "env": {"TOKEN": "t"}},
            "web": {"type": "http", "url": "http://h/mcp", "headers": {"A": "b"}}}})),
        ..SessionSpec::default()
    };
    let (mut s, log) = connect(spec).await;
    assert_eq!(s.session_id(), Some("sess-1"));
    s.send("hello".into()).await.unwrap();

    let events = drain(&mut s).await;
    // Stops on the permission request.
    assert_eq!(
        events[0],
        HarnessEvent::SessionStarted {
            session_id: "sess-1".into()
        }
    );
    assert_eq!(
        events[1..3],
        [
            HarnessEvent::MessageDelta { text: "Hel".into() },
            HarnessEvent::MessageDelta { text: "lo".into() }
        ]
    );
    assert_eq!(
        events[3],
        HarnessEvent::Message {
            text: "Hello".into()
        }
    );
    assert!(matches!(&events[4], HarnessEvent::ToolCall { id, name, .. }
        if id == "c1" && name == "Run ls"));
    let Some(HarnessEvent::PermissionRequested {
        request_id, tool, ..
    }) = events.last()
    else {
        panic!("expected permission request: {events:?}");
    };
    assert_eq!(tool, "Run ls");

    s.answer_permission(&request_id.clone(), PermissionDecision::Allow)
        .await
        .unwrap();
    let rest = drain(&mut s).await;
    assert_eq!(
        rest,
        vec![
            HarnessEvent::ToolResult {
                id: "c1".into(),
                output: json!({"stdout": "file.txt"}),
                is_error: false
            },
            HarnessEvent::MessageDelta {
                text: " done".into()
            },
            HarnessEvent::Message {
                text: " done".into()
            },
            HarnessEvent::TurnCompleted {
                usage: Some(TokenUsage {
                    input_tokens: 10,
                    output_tokens: 3,
                    cached_input_tokens: None,
                })
            },
        ]
    );

    let log = log.lock().unwrap();
    let init = &log[0]["params"];
    assert_eq!(init["clientCapabilities"]["terminal"], false);
    assert_eq!(init["clientCapabilities"]["fs"]["readTextFile"], false);
    let new = log.iter().find(|m| m["method"] == "session/new").unwrap();
    assert_eq!(new["params"]["cwd"], "/work");
    assert_eq!(
        new["params"]["mcpServers"],
        json!([
            {"name": "hp", "command": "hp-mcp", "args": ["--x"],
             "env": [{"name": "TOKEN", "value": "t"}]},
            {"type": "http", "name": "web", "url": "http://h/mcp",
             "headers": [{"name": "A", "value": "b"}]}
        ])
    );
    // Unsupported client method answered with method-not-found.
    let reply = log.iter().find(|m| m["id"] == json!(900)).unwrap();
    assert_eq!(reply["error"]["code"], -32601);
    // Allow picks allow_once, not allow_always.
    let perm = log.iter().find(|m| m["id"] == json!(5)).unwrap();
    assert_eq!(perm["result"]["outcome"]["optionId"], "y");
}

#[test]
fn acp_mcp_entries_pass_through() {
    let entry = json!({"type": "http", "name": "honeypot", "url": "http://h/mcp",
        "headers": [{"name": "Authorization", "value": "Bearer t"}]});
    assert_eq!(
        mcp_servers(Some(&json!({"mcpServers": [entry.clone()]}))),
        json!([entry.clone()])
    );
    assert_eq!(mcp_servers(Some(&json!([entry.clone()]))), json!([entry]));
    assert_eq!(mcp_servers(None), json!([]));
}

#[tokio::test]
async fn what_can_only_be_allowed_for_good_is_refused_and_said() {
    let (mut s, log) = connect(SessionSpec::default()).await;
    s.send("for good".into()).await.unwrap();
    s.send("only for good".into()).await.unwrap();
    let events = drain(&mut s).await;
    let said = |e: &HarnessEvent| matches!(e, HarnessEvent::OnlyForGood { .. });
    assert!(events.iter().any(said), "{events:?}");
    let asked = |e: &HarnessEvent| matches!(e, HarnessEvent::PermissionRequested { .. });
    assert!(!events.iter().any(asked), "{events:?}");
    // The turn goes on without the tool.
    let last = events.last();
    assert!(
        matches!(last, Some(HarnessEvent::TurnCompleted { .. })),
        "{events:?}"
    );
    let log = log.lock().unwrap();
    let answers = log.iter().filter(|m| m["id"] == json!(5));
    let outcomes: Vec<&Value> = answers.map(|m| &m["result"]["outcome"]).collect();
    let once = json!({"outcome": "selected", "optionId": "n"});
    // Never the "no" that the agent would remember.
    let never = json!({"outcome": "cancelled"});
    assert_eq!(outcomes, [&once, &never]);
}

#[tokio::test]
async fn deny_selects_reject_option_and_fails_tool() {
    let (mut s, _log) = connect(SessionSpec::default()).await;
    s.send("hello".into()).await.unwrap();
    let events = drain(&mut s).await;
    let Some(HarnessEvent::PermissionRequested { request_id, .. }) = events.last() else {
        panic!("no permission");
    };
    s.answer_permission(&request_id.clone(), PermissionDecision::Deny)
        .await
        .unwrap();
    let rest = drain(&mut s).await;
    assert!(matches!(
        rest[0],
        HarnessEvent::ToolResult { is_error: true, .. }
    ));
    let err = s
        .answer_permission("nope", PermissionDecision::Allow)
        .await
        .unwrap_err();
    assert!(matches!(err, HarnessError::UnknownPermission(_)));
}

#[tokio::test]
async fn resume_uses_session_load_and_drops_replay() {
    let spec = SessionSpec {
        resume: Some("old-sess".into()),
        ..SessionSpec::default()
    };
    let (mut s, log) = connect(spec).await;
    assert_eq!(s.session_id(), Some("old-sess"));
    let events = drain(&mut s).await;
    assert_eq!(
        events,
        vec![HarnessEvent::SessionStarted {
            session_id: "old-sess".into()
        }]
    );
    let log = log.lock().unwrap();
    let load = log.iter().find(|m| m["method"] == "session/load").unwrap();
    assert_eq!(load["params"]["sessionId"], "old-sess");
    assert!(log.iter().all(|m| m["method"] != "session/new"));
}

#[tokio::test]
async fn images_become_image_blocks_when_the_agent_declares_them() {
    let (mut s, log) = connect(SessionSpec::default()).await;
    assert_eq!(s.mid_turn(), MidTurn::Queue);
    assert!(s.accepts_images());
    s.send(UserMessage {
        text: "hello".into(),
        images: vec![crate::ImageInput {
            media_type: "image/png".into(),
            data: vec![1, 2, 3],
        }],
    })
    .await
    .unwrap();
    drain(&mut s).await;
    let log = log.lock().unwrap();
    let prompt = log
        .iter()
        .find(|m| m["method"] == "session/prompt")
        .unwrap();
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(
        blocks.last().unwrap(),
        &json!({"type": "image", "mimeType": "image/png", "data": "AQID"})
    );
}

#[tokio::test]
async fn plan_updates_carry_the_whole_list() {
    let (mut s, _) = connect(SessionSpec::default()).await;
    s.send("plan".into()).await.unwrap();
    let plans: Vec<_> = drain(&mut s)
        .await
        .into_iter()
        .filter(|e| matches!(e, HarnessEvent::Plan { .. }))
        .collect();
    let step = |title: &str, status| PlanStep {
        result: None,
        title: title.into(),
        status,
    };
    assert_eq!(
        plans,
        vec![
            HarnessEvent::Plan {
                steps: vec![
                    step("Read", PlanStatus::Completed),
                    step("Write", PlanStatus::InProgress),
                    step("Test", PlanStatus::Pending),
                ]
            },
            HarnessEvent::Plan { steps: vec![] },
        ]
    );
}

#[tokio::test]
async fn quota_error_maps_to_quota_exhausted() {
    let (mut s, _) = connect(SessionSpec::default()).await;
    s.send("quota".into()).await.unwrap();
    let events = drain(&mut s).await;
    assert_eq!(events[1], HarnessEvent::QuotaExhausted { resets_at: None });
}

#[tokio::test]
async fn interrupt_stops_the_turn_and_cancels_its_requests() {
    let (mut s, log) = connect(SessionSpec::default()).await;
    // Nothing runs: nothing to stop.
    s.interrupt().await.unwrap();
    s.send("slow".into()).await.unwrap();
    s.interrupt().await.unwrap();
    let stopped = HarnessEvent::TurnStopped { unread: 0 };
    assert_eq!(drain(&mut s).await.last(), Some(&stopped));
    s.send("go".into()).await.unwrap();
    let events = drain(&mut s).await;
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::PermissionRequested { .. })
    ));
    s.interrupt().await.unwrap();
    assert_eq!(drain(&mut s).await.last(), Some(&stopped));
    let log = log.lock().unwrap();
    let answer = log.iter().find(|m| m["id"] == 5).unwrap();
    assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
}

#[tokio::test]
async fn stop_sends_cancel_and_ends_session() {
    let (mut s, log) = connect(SessionSpec::default()).await;
    s.send("slow".into()).await.unwrap();
    s.send("queued".into()).await.unwrap(); // queued, not sent mid-turn
    s.stop().await.unwrap();
    assert!(matches!(
        s.send("x".into()).await,
        Err(HarnessError::Closed)
    ));
    assert_eq!(s.next_event().await, None);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let log = log.lock().unwrap();
    assert!(log.iter().any(|m| m["method"] == "session/cancel"));
    assert_eq!(
        log.iter()
            .filter(|m| m["method"] == "session/prompt")
            .count(),
        1
    );
}

#[tokio::test]
async fn process_exit_yields_exited() {
    let (mut s, _) = connect(SessionSpec::default()).await;
    s.send("die".into()).await.unwrap();
    let events = drain(&mut s).await;
    assert_eq!(events.last(), Some(&HarnessEvent::Exited { code: None }));
    assert!(matches!(
        s.send("x".into()).await,
        Err(HarnessError::Closed)
    ));
}
