//! A Codex session without built-in tools (spec §17): against the fake `codex`, then, on demand,
//! what the installed Codex really gives to a model. No model answers: a server of this test
//! plays the provider.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_core::ToolSelection;
use honeypot_harness::codex::CodexHarness;
use honeypot_harness::{Harness, HarnessEvent, HarnessSession, SessionSpec};
use serde_json::{Value, json};

fn no_tools(workdir: &Path) -> SessionSpec {
    SessionSpec {
        workdir: workdir.to_owned(),
        tools: ToolSelection {
            allow: Some(Vec::new()),
            deny: None,
        },
        ..SessionSpec::default()
    }
}

async fn events(session: &mut dyn HarnessSession) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(60), session.next_event())
        .await
        .expect("timeout")
    {
        out.push(event);
    }
    out
}

fn fake() -> CodexHarness {
    CodexHarness::with_command(env!("CARGO_BIN_EXE_fake_codex"), vec!["app-server".into()])
}

#[tokio::test]
async fn a_built_in_tool_ends_the_session() {
    for work in ["command", "patch"] {
        let dir = tempfile::tempdir().unwrap();
        let mut session = fake().start(no_tools(dir.path())).await.expect("start");
        session.send(work.into()).await.expect("send");
        let events = events(session.as_mut()).await;
        assert!(
            matches!(events.last(), Some(HarnessEvent::Error { .. })),
            "{events:?}"
        );
        let asked = |e: &HarnessEvent| {
            matches!(
                e,
                HarnessEvent::PermissionRequested { .. } | HarnessEvent::ToolCall { .. }
            )
        };
        assert!(!events.iter().any(asked), "{events:?}");
        assert!(session.send("more".into()).await.is_err());
        session.stop().await.expect("stop");
    }
}

#[tokio::test]
async fn an_older_codex_opens_without_the_settings_it_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("record.jsonl");
    let mut spec = no_tools(dir.path());
    let path = record.to_string_lossy().into_owned();
    spec.env.insert("FAKE_CODEX_RECORD".into(), path);
    spec.env.insert("FAKE_CODEX_OLD".into(), "1".into());
    let mut session = fake().start(spec).await.expect("start");
    session.send("hello".into()).await.expect("send");
    let events = events(session.as_mut()).await;
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::TurnCompleted { .. })
    ));
    session.stop().await.expect("stop");

    let record = std::fs::read_to_string(record).unwrap();
    let sent: Vec<Value> = record
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let of = |method: &str| -> Vec<&Value> {
        sent.iter()
            .filter(|m| m["method"] == method)
            .map(|m| &m["params"])
            .collect()
    };
    assert_eq!(of("initialize")[0]["capabilities"]["experimentalApi"], true);
    let opened = of("thread/start");
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[1]["config"]["features.shell_tool"], false);
    assert_eq!(of("turn/start")[0]["environments"], json!([]));
}

/// What the local server was sent.
#[derive(Default)]
struct Seen {
    requests: Vec<Value>,
    /// What the fake model does in its first answer.
    first: Vec<Value>,
}

/// Plays the model provider (`/v1/responses`) and the MCP servers (`/mcp/<name>`).
fn serve(seen: Arc<Mutex<Seen>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = Arc::clone(&seen);
            std::thread::spawn(move || answer(stream, &seen));
        }
    });
    port
}

fn answer(mut stream: TcpStream, seen: &Mutex<Seen>) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let path = first.split(' ').nth(1)?.to_owned();
    let (status, kind, text) = if !first.starts_with("POST") {
        ("405 Method Not Allowed", "text/plain", String::new())
    } else if let Some(name) = path.strip_prefix("/mcp/") {
        match mcp(name, &body) {
            Some(answer) => ("200 OK", "application/json", answer.to_string()),
            None => ("202 Accepted", "application/json", String::new()),
        }
    } else {
        ("200 OK", "text/event-stream", model(seen, body))
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    stream.write_all((head + &text).as_bytes()).ok()
}

fn mcp(name: &str, request: &Value) -> Option<Value> {
    let id = request.get("id")?;
    let result = match request["method"].as_str()? {
        "initialize" => json!({"protocolVersion": request["params"]["protocolVersion"],
            "capabilities": {"tools": {}}, "serverInfo": {"name": name, "version": "1"}}),
        "tools/list" => json!({"tools": [{"name": format!("{name}_tool"), "description": "x",
            "inputSchema": {"type": "object", "properties": {}}}]}),
        _ => json!({}),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn model(seen: &Mutex<Seen>, request: Value) -> String {
    let mut seen = seen.lock().expect("lock");
    seen.requests.push(request);
    let mut items = std::mem::take(&mut seen.first);
    if items.is_empty() {
        items.push(json!({"type": "message", "role": "assistant", "id": "m",
            "content": [{"type": "output_text", "text": "ok"}]}));
    }
    let mut events = vec![json!({"type": "response.created", "response": {"id": "r"}})];
    let done = |item| json!({"type": "response.output_item.done", "output_index": 0, "item": item});
    events.extend(items.into_iter().map(done));
    events.push(json!({"type": "response.completed", "response": {"id": "r",
        "usage": {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2}}}));
    let line = |e: &Value| {
        format!(
            "event: {}\ndata: {e}\n\n",
            e["type"].as_str().unwrap_or_default()
        )
    };
    events.iter().map(line).collect()
}

/// The names of the tools of a request, with those a script may call.
fn tool_names(request: &Value) -> Vec<String> {
    fn read(tools: &Value, prefix: &str, out: &mut Vec<String>) {
        for tool in tools.as_array().into_iter().flatten() {
            let name = tool["name"].as_str().or(tool["type"].as_str());
            let name = format!("{prefix}{}", name.unwrap_or_default());
            if tool["type"] == "namespace" {
                read(&tool["tools"], &format!("{name}."), out);
                continue;
            }
            let about = tool["description"].as_str().unwrap_or_default();
            let nested = about.lines().filter_map(|line| line.strip_prefix("### `"));
            out.extend(nested.map(|n| format!("{name} > {}", n.trim_end_matches('`'))));
            out.push(name);
        }
    }
    let mut out = Vec::new();
    read(&request["tools"], "", &mut out);
    for item in request["input"].as_array().into_iter().flatten() {
        if item["type"] == "additional_tools" {
            read(&item["tools"], "", &mut out);
        }
    }
    out.sort();
    out
}

/// One turn of the installed Codex, in a home folder of its own. Gives the requests its model got.
async fn real_turn(model: &str, closed: bool, first: Vec<Value>) -> Vec<Value> {
    let seen = Arc::new(Mutex::new(Seen {
        first,
        ..Seen::default()
    }));
    let port = serve(Arc::clone(&seen));
    let dir = tempfile::tempdir().expect("home");
    let work = dir.path().join("work");
    std::fs::create_dir(&work).expect("home");
    std::fs::write(work.join("secret.txt"), "the secret\n").expect("home");
    let config = format!(
        "model_provider = \"local\"\ncheck_for_update_on_startup = false\n\
         [model_providers.local]\nname = \"local\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n\
         wire_api = \"responses\"\n[analytics]\nenabled = false\n\
         [mcp_servers.mine]\nurl = \"http://127.0.0.1:{port}/mcp/mine\"\n\
         [mcp_servers.\"my.notes\"]\nurl = \"http://127.0.0.1:{port}/mcp/notes\"\n"
    );
    std::fs::write(dir.path().join("config.toml"), config).expect("home");
    let mut spec = no_tools(&work);
    if !closed {
        spec.tools.allow = None;
    }
    spec.model = Some(model.into());
    spec.mcp_config = Some(json!({"mcpServers": [{"type": "http", "name": "honeypot",
        "url": format!("http://127.0.0.1:{port}/mcp/honeypot"), "headers": []}]}));
    let home = dir.path().to_string_lossy().into_owned();
    // Nothing goes out of this machine.
    let nowhere = "http://127.0.0.1:9";
    for (key, value) in [
        ("CODEX_HOME", home.as_str()),
        ("HTTP_PROXY", nowhere),
        ("HTTPS_PROXY", nowhere),
        ("ALL_PROXY", nowhere),
        ("NO_PROXY", "127.0.0.1"),
        ("OPENAI_API_KEY", ""),
        ("CODEX_API_KEY", ""),
    ] {
        spec.env.insert(key.into(), value.into());
    }
    let mut session = CodexHarness::new().start(spec).await.expect("start");
    session.send("hi".into()).await.expect("send");
    let events = events(session.as_mut()).await;
    assert!(
        matches!(events.last(), Some(HarnessEvent::TurnCompleted { .. })),
        "{events:?}"
    );
    session.stop().await.expect("stop");
    let seen = seen.lock().expect("lock");
    seen.requests.clone()
}

/// Every tool a session without built-in tools may still see: none reads a file, runs a command
/// or reaches the network.
const LEFT: [&str; 11] = [
    "apply_patch",
    "clock__curr_time",
    "exec",
    "honeypot_tool",
    "list_mcp_resource_templates",
    "list_mcp_resources",
    "mcp__honeypot__honeypot_tool",
    "read_mcp_resource",
    "send_message_to_user_async",
    "tool_search",
    "wait",
];

#[tokio::test]
#[ignore = "needs the Codex CLI; run it when Codex changes, with --nocapture for the lists"]
async fn the_installed_codex_gives_no_tool_that_reads() {
    for model in ["gpt-5.5", "gpt-5.6-sol", "gpt-6.3-astra", "unknown-model"] {
        let before = tool_names(&real_turn(model, false, Vec::new()).await[0]);
        let after = tool_names(&real_turn(model, true, Vec::new()).await[0]);
        println!("{model}\n  before: {before:?}\n  after: {after:?}");
        assert!(
            before.iter().any(|name| name.ends_with("exec_command")),
            "the test no longer sees the tools of Codex: {before:?}"
        );
        for name in after {
            let short = name.rsplit([' ', '.']).next().unwrap_or_default();
            assert!(LEFT.contains(&short), "{model}: {name}");
        }
    }
    // The tool whose name stays says nothing of the files, not even that they exist.
    let patch = |file: &str, line: &str| {
        json!({"type": "custom_tool_call", "call_id": format!("{file}{line}"), "name": "apply_patch",
            "input": format!("*** Begin Patch\n*** Update File: {file}\n@@\n-{line}\n+x\n*** End Patch")})
    };
    let calls = vec![
        patch("secret.txt", "the secret"),
        patch("secret.txt", "a guess"),
        patch("missing.txt", "a guess"),
    ];
    let requests = real_turn("gpt-5.5", true, calls).await;
    let input = requests[1]["input"].as_array().unwrap();
    let answers: Vec<&Value> = input
        .iter()
        .filter(|item| item["type"] == "custom_tool_call_output")
        .map(|item| &item["output"])
        .collect();
    println!("apply_patch: {answers:?}");
    assert_eq!(answers.len(), 3);
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
}
