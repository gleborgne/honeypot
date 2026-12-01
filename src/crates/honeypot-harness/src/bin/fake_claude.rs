//! Fake `claude` executable for tests (never talks to a real LLM).
//!
//! Environment:
//! - `FAKE_CLAUDE_RECORD`: file receiving a JSON object `{args, cwd, env}` at startup.
//! - `FAKE_CLAUDE_SCRIPT`: transcript file; turns are separated by a `---` line. Each line
//!   read on stdin prints the next turn. A turn whose first line is `#exit N` exits with N.
//! - `FAKE_CLAUDE_STDIN`: file where every stdin line is appended.
//! - `FAKE_CLAUDE_STDERR`: text written to stderr at startup.
//! - `FAKE_CLAUDE_REPLAY`: when set, every stdin user message is echoed on stdout first, as
//!   `--replay-user-messages` does.

use std::io::{BufRead, Write};

fn main() {
    if let Ok(path) = std::env::var("FAKE_CLAUDE_RECORD") {
        let record = serde_json::json!({
            "args": std::env::args().skip(1).collect::<Vec<_>>(),
            "cwd": std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "env": { "HONEYPOT_TEST_VAR": std::env::var("HONEYPOT_TEST_VAR").ok() },
        });
        let _ = std::fs::write(path, record.to_string());
    }
    if let Ok(text) = std::env::var("FAKE_CLAUDE_STDERR") {
        eprintln!("{text}");
    }
    let script = std::env::var("FAKE_CLAUDE_SCRIPT")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let mut turns = script.split("\n---\n").map(str::to_owned);
    let stdin_log = std::env::var("FAKE_CLAUDE_STDIN").ok();
    let replay = std::env::var_os("FAKE_CLAUDE_REPLAY").is_some();

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if let Some(path) = &stdin_log
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
        {
            let _ = writeln!(f, "{line}");
        }
        if replay && let Ok(mut msg) = serde_json::from_str::<serde_json::Value>(&line) {
            msg["isReplay"] = serde_json::Value::Bool(true);
            let _ = writeln!(stdout, "{msg}");
            let _ = stdout.flush();
        }
        let Some(turn) = turns.next() else { continue };
        if let Some(code) = turn.trim().strip_prefix("#exit ") {
            std::process::exit(code.trim().parse().unwrap_or(1));
        }
        let _ = writeln!(stdout, "{}", turn.trim_end());
        let _ = stdout.flush();
    }
}
