//! Fake `agy acp` executable for tests (never talks to a real LLM).
//!
//! Environment:
//! - `FAKE_AGY_RECORD`: file receiving one JSON line per event: `{args, cwd}` at startup,
//!   then every message read on stdin.
//! - `FAKE_AGY_HEARTBEAT`: a worker process is started, as `--process-per-session` does; it
//!   appends to this file until it is killed. Closing stdin ends the front process only.
//!
//! A prompt whose last text is `empty` ends with `end_turn` and nothing else, as `agy` does
//! when the turn fails. `permissions` asks for a shell command and for a HoneyPot tool, and
//! ends the turn once both are answered.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

fn append(path: Option<&str>, line: &str) {
    if let Some(path) = path
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn worker(heartbeat: &str) {
    // Bounded, so a failed test leaves nothing running for long.
    for _ in 0..600 {
        append(Some(heartbeat), ".");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn send(message: &Value) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{message}");
    let _ = stdout.flush();
}

/// A permission request, as `agy` sends it.
fn ask(id: &str, name: &str, args: Value) {
    send(
        &json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": {
        "sessionId": "agy-1",
        "toolCall": {"toolCallId": id, "name": name, "title": "Some text", "args": args,
            "rawInput": args, "status": "pending"},
        "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let heartbeat = std::env::var("FAKE_AGY_HEARTBEAT").ok();
    if args.first().map(String::as_str) == Some("--worker") {
        if let Some(heartbeat) = &heartbeat {
            worker(heartbeat);
        }
        return;
    }
    let record = std::env::var("FAKE_AGY_RECORD").ok();
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned());
    append(
        record.as_deref(),
        &json!({"args": args, "cwd": cwd.unwrap_or_default()}).to_string(),
    );
    match args.first().map(String::as_str) {
        Some("--version") => return println!("1.6.4"),
        Some("usage") => {
            return send(
                &json!({"status": "SUCCESS", "command": {"name": "usage", "data":
                {"groups": [{"name": "Gemini", "buckets": [{"id": "gemini-5h", "window": "5h",
                    "remaining_fraction": 0.54, "reset_time": "2060-01-01T00:00:00Z"}]}]}}}),
            );
        }
        _ => {}
    }
    if heartbeat.is_some()
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = Command::new(exe)
            .arg("--worker")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    // `(prompt id, answers still expected)` of a `permissions` prompt.
    let mut asking: Option<(Value, usize)> = None;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        append(record.as_deref(), &line);
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = msg["id"].clone();
        let reply = |result: Value| send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match msg["method"].as_str() {
            Some("initialize") => reply(json!({"protocolVersion": 1})),
            Some("session/new") => {
                reply(json!({"sessionId": "agy-1", "configOptions": [
                    {"id": "model", "currentValue": "neon", "options": [
                        {"value": "neon", "name": "Neon"}, {"value": "team", "name": "Team"}]}]}));
                send(
                    &json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                    "sessionId": "agy-1", "update": {
                        "sessionUpdate": "available_commands_update", "availableCommands": [
                            {"name": "plan", "description": "Plans first",
                             "input": {"hint": "<goal>"}},
                            {"name": "/goal", "description": "Sets a goal"}]}}}),
                );
            }
            Some("session/resume") => reply(json!({})),
            Some("session/set_config_option") if msg["params"]["value"] == "unknown" => {
                send(&json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32602, "message": "Unknown model ID: unknown"}}));
            }
            // Only `neon` has effort levels.
            Some("session/set_config_option") if msg["params"]["value"] == "neon" => {
                reply(
                    json!({"configOptions": [{"id": "thought_level", "options": [
                    {"value": "low", "name": "Low"}, {"value": "xhigh", "name": "Extra"}]}]}),
                );
            }
            Some("session/set_config_option") => reply(json!({"configOptions": []})),
            Some("session/prompt") => {
                let text = msg["params"]["prompt"]
                    .as_array()
                    .and_then(|blocks| blocks.last())
                    .and_then(|b| b["text"].as_str());
                if text == Some("permissions") {
                    ask("p1", "run_command", json!({"CommandLine": "git status"}));
                    ask("p2", "mcp_honeypot_write_artifact", json!({"name": "a.md"}));
                    asking = Some((id, 2));
                    continue;
                }
                if text != Some("empty") {
                    send(
                        &json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                        "sessionId": "agy-1",
                        "update": {"sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": "ok"}}}}),
                    );
                }
                reply(json!({"stopReason": "end_turn"}));
            }
            Some(_) => {}
            None => {
                if let Some((prompt, left)) = &mut asking {
                    *left -= 1;
                    if *left == 0 {
                        send(&json!({"jsonrpc": "2.0", "id": prompt,
                            "result": {"stopReason": "end_turn"}}));
                        asking = None;
                    }
                }
            }
        }
    }
}
