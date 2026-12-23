//! Fake `pi --mode rpc` executable for tests (never talks to a real LLM).
//!
//! Environment:
//! - `FAKE_PI_RECORD`: file receiving one JSON line per event: `{args, servers}` at startup, then
//!   every message read on stdin.
//! - `FAKE_PI_START`: `silent` ends at once, `broken` says the extension of HoneyPot failed.
//!
//! What a prompt does depends on its text:
//! - `tool`: asks for a shell command, runs it if allowed;
//! - `hang`: starts to answer, and goes on until `abort`, or a message that joins the run;
//! - `late`: ends its run with the queue unread, for a message sent meanwhile;
//! - `quota`: the provider refuses;
//! - `/handled`: a command of an extension, which starts no run;
//! - anything else is answered with `ok`.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn send(message: &Value) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{message}");
    let _ = stdout.flush();
}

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

fn user(text: &str) {
    send(&json!({"type": "message_start", "message": {"role": "user", "content": text}}));
}

fn delta(text: &str) {
    send(&json!({"type": "message_update",
        "assistantMessageEvent": {"type": "text_delta", "delta": text}}));
}

/// The end of a message of the model.
fn answer(text: &str, stop: &str, error: Option<&str>) {
    send(&json!({"type": "message_end", "message": {
        "role": "assistant", "content": [{"type": "text", "text": text}],
        "stopReason": stop, "errorMessage": error,
        "usage": {"input": 10, "cacheRead": 5, "cacheWrite": 0, "output": 2, "totalTokens": 17}}}));
}

fn settle() {
    send(&json!({"type": "agent_end"}));
    send(&json!({"type": "agent_settled"}));
}

#[derive(Default)]
struct Fake {
    /// The prompt of the active run.
    running: Option<String>,
    queue: Vec<String>,
}

impl Fake {
    fn prompt(&mut self, text: &str) -> &'static str {
        if text == "/handled" {
            return "handled";
        }
        if self.running.is_some() {
            self.queue.push(text.to_owned());
            return "queued";
        }
        self.running = Some(text.to_owned());
        "started"
    }

    /// What follows the answer to a prompt.
    fn play(&mut self, disposition: &str, text: &str) {
        match (disposition, text) {
            ("started", _) => {
                send(&json!({"type": "agent_start"}));
                user(text);
                match text {
                    "tool" => {
                        let call = json!({"id": "t1", "tool": "bash", "input": {"command": "ls"}});
                        send(&json!({"type": "extension_ui_request", "id": "ask-1",
                            "method": "confirm", "title": "honeypot:permission",
                            "message": call.to_string()}));
                    }
                    "hang" | "late" => delta("so"),
                    "quota" => {
                        answer("", "error", Some("429 Too Many Requests"));
                        self.end();
                    }
                    _ => {
                        delta("o");
                        delta("k");
                        answer("ok", "stop", None);
                        self.end();
                    }
                }
            }
            ("queued", text) => match self.running.as_deref() {
                Some("hang") => {
                    self.queue.clear();
                    answer("so far", "toolUse", None);
                    user(text);
                    answer("both", "stop", None);
                    self.end();
                }
                Some("late") => {
                    answer("so", "stop", None);
                    self.end();
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn end(&mut self) {
        self.running = None;
        settle();
    }
}

fn main() {
    let record = std::env::var("FAKE_PI_RECORD").ok();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let servers = std::env::var("HONEYPOT_PI_MCP_SERVERS").unwrap_or_default();
    append(
        record.as_deref(),
        &json!({"args": args, "servers": servers}).to_string(),
    );
    match std::env::var("FAKE_PI_START").as_deref() {
        Ok("silent") => std::process::exit(3),
        Ok("broken") => send(&json!({"type": "extension_error",
            "extensionPath": "/s/honeypot.js", "event": "load", "error": "no such function"})),
        _ => send(
            &json!({"type": "extension_ui_request", "id": "s", "method": "setStatus",
            "statusKey": "honeypot", "statusText": "ready"}),
        ),
    }

    let mut fake = Fake::default();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        append(record.as_deref(), &line);
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let kind = message["type"].as_str().unwrap_or_default();
        let reply = |data: Value| {
            send(
                &json!({"type": "response", "id": message["id"], "command": kind,
                "success": true, "data": data}),
            );
        };
        match kind {
            "get_state" => reply(json!({"model": {"contextWindow": 1000}, "messageCount": 0})),
            "set_model" if message["modelId"] == "unknown" => {
                send(
                    &json!({"type": "response", "id": message["id"], "command": kind,
                    "success": false, "error": "Model not found: p/unknown"}),
                );
            }
            "set_model" => reply(json!({"contextWindow": 2000})),
            "get_commands" => reply(json!({"commands": [
                {"name": "skill:greet", "description": "Says hello", "source": "skill"}]})),
            "prompt" => {
                let text = message["message"].as_str().unwrap_or_default();
                let disposition = fake.prompt(text);
                reply(json!({"disposition": disposition}));
                fake.play(disposition, text);
            }
            "clear_queue" => {
                fake.queue.clear();
                reply(json!({"steering": [], "followUp": []}));
            }
            "abort" => {
                if fake.running.is_some() {
                    answer("so", "aborted", None);
                    fake.end();
                }
                // As the real one: once the run is over.
                reply(Value::Null);
            }
            "compact" => {
                send(&json!({"type": "compaction_start", "reason": "manual"}));
                send(&json!({"type": "compaction_end", "reason": "manual",
                    "result": {"tokensBefore": 900, "estimatedTokensAfter": 100}}));
                reply(json!({"tokensBefore": 900}));
            }
            "extension_ui_response" => {
                let allowed = message["confirmed"] == true;
                if allowed {
                    send(&json!({"type": "tool_execution_start", "toolCallId": "t1",
                        "toolName": "bash", "args": {"command": "ls"}}));
                }
                if fake.running.as_deref() == Some("tool") {
                    let text = if allowed {
                        "a.txt"
                    } else {
                        "Permission denied by HoneyPot."
                    };
                    send(&json!({"type": "tool_execution_end", "toolCallId": "t1",
                        "toolName": "bash", "isError": !allowed,
                        "result": {"content": [{"type": "text", "text": text}]}}));
                    answer("done", "stop", None);
                    fake.end();
                }
            }
            _ => reply(Value::Null),
        }
    }
}
