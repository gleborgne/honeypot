//! Fake `claude` executable for tests (never talks to a real LLM).
//!
//! Environment:
//! - `FAKE_CLAUDE_RECORD`: file receiving a JSON object `{args, cwd, env}` at startup.
//! - `FAKE_CLAUDE_SCRIPT`: transcript file; turns are separated by a `---` line. Each line
//!   read on stdin prints the next turn. A turn whose first line is `#exit N` exits with N.
//!   A line `#wait MS` waits before the next line.
//! - `FAKE_CLAUDE_STDIN`: file where every stdin line is appended.
//! - `FAKE_CLAUDE_STDERR`: text written to stderr at startup.
//! - `FAKE_CLAUDE_REPLAY`: when set, every stdin user message is echoed on stdout first, as
//!   `--replay-user-messages` does.
//! - `FAKE_CLAUDE_CONTROL`: `ignore` or `refuse` the control requests. They are accepted
//!   otherwise, and an `interrupt` ends the running turn as the real CLI does.
//! - `FAKE_CLAUDE_FAREWELL`: file written a moment after the end of stdin, just before
//!   exiting: absent when the process was killed.
//!
//! `auth status` prints the file `FAKE_CLAUDE_STATUS` (exit code 1 without one) and adds a
//! line to the file `FAKE_CLAUDE_STATUS_CALLS`. `auth login` prints an address, then follows
//! `FAKE_CLAUDE_LOGIN`: `browser` succeeds by itself, `code` asks for a code and only takes
//! `good`, `wait` never ends. A success writes a signed-in `FAKE_CLAUDE_STATUS`.

use std::io::{BufRead, Write};
use std::time::Duration;

use serde_json::{Value, json};

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn append(path: &str, line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}

fn print(line: &str) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn auth(command: &str) -> i32 {
    let status = var("FAKE_CLAUDE_STATUS").unwrap_or_default();
    if command == "status" {
        if let Some(calls) = var("FAKE_CLAUDE_STATUS_CALLS") {
            append(&calls, "status");
        }
        return match std::fs::read_to_string(status) {
            Ok(text) => {
                print(&text);
                0
            }
            Err(_) => 1,
        };
    }
    print(
        "Opening browser to sign in…\nIf the browser didn't open, visit: \
         https://claude.com/cai/oauth/authorize?code=true&state=fake\n",
    );
    match var("FAKE_CLAUDE_LOGIN").as_deref() {
        Some("code") => {
            print!("Paste code here if prompted > ");
            let _ = std::io::stdout().flush();
            let mut code = String::new();
            let _ = std::io::stdin().read_line(&mut code);
            if code.trim() != "good" {
                eprintln!("Login failed: invalid code");
                return 1;
            }
        }
        Some("wait") => std::thread::sleep(Duration::from_secs(600)),
        _ => std::thread::sleep(Duration::from_millis(50)),
    }
    let _ = std::fs::write(status, json!({"loggedIn": true}).to_string());
    0
}

/// Answers a control request; whether it ended the running turn.
fn control(request: &Value) {
    let id = &request["request_id"];
    match var("FAKE_CLAUDE_CONTROL").as_deref() {
        Some("ignore") => return,
        Some("refuse") => {
            let error = json!({"subtype": "error", "request_id": id, "error": "not supported"});
            return print(&json!({"type": "control_response", "response": error}).to_string());
        }
        _ => {}
    }
    let response = if request["request"]["subtype"] == "initialize" {
        json!({"commands": [
            {"name": "review", "description": "Reviews the changes", "argumentHint": "<branch>"},
            {"name": "compact", "description": "", "argumentHint": ""}]})
    } else if request["request"]["subtype"] == "get_usage" {
        json!({"rate_limits_available": true, "rate_limits": {
            "five_hour": {"utilization": 73, "resets_at": "2060-01-01T00:00:00Z"}}})
    } else if request["request"]["subtype"] == "get_context_usage"
        && let Some(window) = var("FAKE_CLAUDE_WINDOW").and_then(|w| w.parse::<u64>().ok())
    {
        json!({"totalTokens": 12, "maxTokens": window, "rawMaxTokens": window})
    } else {
        json!({})
    };
    let success = json!({"subtype": "success", "request_id": id, "response": response});
    print(&json!({"type": "control_response", "response": success}).to_string());
    if request["request"]["subtype"] == "interrupt" {
        print(
            &json!({"type": "user", "message": {"role": "user", "content": [
                {"type": "text", "text": "[Request interrupted by user]"}]}})
            .to_string(),
        );
        print(
            &json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
                "terminal_reason": "aborted_streaming"})
            .to_string(),
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [group, command, ..] = args.as_slice()
        && group == "auth"
    {
        std::process::exit(auth(command));
    }
    if let Some(path) = var("FAKE_CLAUDE_RECORD") {
        let record = json!({
            "args": args,
            "cwd": std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "env": {
                "HONEYPOT_TEST_VAR": var("HONEYPOT_TEST_VAR"),
                "CLAUDE_CODE_ARTIFACT": var("CLAUDE_CODE_ARTIFACT"),
            },
        });
        let _ = std::fs::write(path, record.to_string());
    }
    if let Some(text) = var("FAKE_CLAUDE_STDERR") {
        eprintln!("{text}");
    }
    let script = var("FAKE_CLAUDE_SCRIPT")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let mut turns = script.split("\n---\n").map(str::to_owned);
    let stdin_log = var("FAKE_CLAUDE_STDIN");
    let replay = std::env::var_os("FAKE_CLAUDE_REPLAY").is_some();

    let stdin = std::io::stdin();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if let Some(path) = &stdin_log {
            append(path, &line);
        }
        let message = serde_json::from_str::<Value>(&line).ok();
        if let Some(request) = message.as_ref().filter(|m| m["type"] == "control_request") {
            control(request);
            continue;
        }
        if replay && let Some(mut msg) = message {
            msg["isReplay"] = Value::Bool(true);
            print(&msg.to_string());
        }
        let Some(turn) = turns.next() else { continue };
        if let Some(code) = turn.trim().strip_prefix("#exit ") {
            std::process::exit(code.trim().parse().unwrap_or(1));
        }
        for line in turn.trim_end().lines() {
            match line.strip_prefix("#wait ") {
                Some(ms) => std::thread::sleep(Duration::from_millis(ms.parse().unwrap_or(0))),
                None => print(line),
            }
        }
    }
    if let Some(path) = var("FAKE_CLAUDE_FAREWELL") {
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::write(path, "ended");
    }
}
