//! Fake `codex app-server` executable for tests (never talks to a real LLM).
//!
//! Environment: `FAKE_CODEX_RECORD`, a file receiving one JSON line per event: `{args, cwd}` at
//! startup, then every message read on stdin. `FAKE_CODEX_OLD`: refuses the setting
//! `agents.enabled`, as the versions that read it as an agent.
//!
//! The first text of a turn says what it does:
//! - `command`, `patch`: asks for an approval, then says how the action ended;
//! - `wait`: runs until a message comes or it is interrupted. The message `late` is refused, as
//!   when the turn has just ended;
//! - `quota`, `signed out`: fails;
//! - `die`: the process exits with code 3;
//! - anything else is repeated.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

const THREAD: &str = "thread-1";

fn ordinary_sandbox(config: &Value) -> Value {
    let roots = config["sandbox_workspace_write.writable_roots"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    json!({"type": "workspaceWrite", "writableRoots": roots, "networkAccess": true,
        "excludeSlashTmp": true, "excludeTmpdirEnvVar": false})
}

fn opened(params: &Value) -> Value {
    let config = &params["config"];
    let sandbox = match params["sandbox"]
        .as_str()
        .or(config["sandbox_mode"].as_str())
    {
        Some("danger-full-access") => json!({"type": "dangerFullAccess"}),
        Some("read-only") => json!({"type": "readOnly"}),
        _ => ordinary_sandbox(config),
    };
    let approval = params["approvalPolicy"]
        .as_str()
        .or(config["approval_policy"].as_str());
    let reviewer = params["approvalsReviewer"]
        .as_str()
        .or(config["approvals_reviewer"].as_str());
    json!({"thread": {"id": THREAD}, "sandbox": sandbox,
        "approvalPolicy": approval.unwrap_or("on-request"),
        "approvalsReviewer": reviewer.unwrap_or("auto_review")})
}

fn record(line: &Value) {
    if let Some(path) = std::env::var_os("FAKE_CODEX_RECORD")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn send(message: &Value) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{message}");
    let _ = stdout.flush();
}

#[derive(Default)]
struct Server {
    turns: u64,
    /// The item waiting for an approval.
    waiting: Option<Value>,
}

impl Server {
    fn turn(&self) -> String {
        format!("turn-{}", self.turns)
    }

    fn tell(&self, method: &str, mut params: Value) {
        params["threadId"] = json!(THREAD);
        if params["turn"].is_null() {
            params["turnId"] = json!(self.turn());
        }
        send(&json!({"method": method, "params": params}));
    }

    fn start(&mut self) -> Value {
        self.turns += 1;
        json!({"turn": {"id": self.turn(), "status": "inProgress"}})
    }

    fn end(&self, status: &str, error: Value) {
        self.tell(
            "turn/completed",
            json!({"turn": {"id": self.turn(), "status": status, "error": error}}),
        );
    }

    fn say(&self, text: &str) {
        let item = json!({"type": "agentMessage", "id": "m", "text": text});
        self.tell(
            "item/agentMessage/delta",
            json!({"itemId": "m", "delta": text}),
        );
        self.tell("item/completed", json!({"item": item}));
        self.count();
        self.end("completed", Value::Null);
    }

    fn count(&self) {
        let total = self.turns * 10;
        self.tell(
            "thread/tokenUsage/updated",
            json!({"tokenUsage": {"modelContextWindow": 1000,
                "total": {"totalTokens": total + self.turns, "inputTokens": total, "outputTokens": self.turns},
                "last": {"totalTokens": 11, "inputTokens": 10, "outputTokens": 1}}}),
        );
    }

    fn read_by_codex(&self, params: &Value) {
        self.tell(
            "item/completed",
            json!({"item": {"type": "userMessage", "id": "u",
                "clientId": params["clientUserMessageId"], "content": params["input"]}}),
        );
    }

    fn ask(&mut self, method: &str, item: Value, params: Value) {
        self.tell("item/started", json!({"item": item}));
        let mut params = params;
        params["threadId"] = json!(THREAD);
        params["itemId"] = item["id"].clone();
        self.waiting = Some(item);
        send(&json!({"id": 0, "method": method, "params": params}));
    }

    fn run(&mut self, params: &Value) {
        self.read_by_codex(params);
        let text = params["input"][0]["text"].as_str().unwrap_or_default();
        match text {
            "command" => {
                let line = "bash -lc 'git push'";
                self.ask(
                    "item/commandExecution/requestApproval",
                    json!({"type": "commandExecution", "id": "c", "command": line, "status": "inProgress"}),
                    json!({"command": line, "reason": "Publish?"}),
                );
            }
            "patch" | "absolute patch" => {
                let path = |name| {
                    if text == "absolute patch" {
                        json!(
                            std::env::current_dir()
                                .expect("working directory")
                                .join(name)
                        )
                    } else {
                        json!(name)
                    }
                };
                self.ask(
                    "item/fileChange/requestApproval",
                    json!({"type": "fileChange", "id": "p", "status": "inProgress", "changes": [
                        {"path": path("a"), "kind": {"type": "add"}, "diff": "1"},
                        {"path": path("b"), "kind": {"type": "add"}, "diff": "2"}]}),
                    json!({}),
                );
            }
            "wait" => {}
            "two at once" => {
                for (id, text) in [("a", "one "), ("b", "two "), ("a", "more")] {
                    self.tell(
                        "item/agentMessage/delta",
                        json!({"itemId": id, "delta": text}),
                    );
                }
                for (id, text) in [("a", "one more"), ("b", "two ")] {
                    let item = json!({"type": "agentMessage", "id": id, "text": text});
                    self.tell("item/completed", json!({"item": item}));
                }
                self.say("end");
            }
            "quota" => {
                send(
                    &json!({"method": "account/rateLimits/updated", "params": {"rateLimits":
                    {"primary": {"usedPercent": 100, "resetsAt": 1_900_000_000}}}}),
                );
                self.end(
                    "failed",
                    json!({"message": "No more.", "codexErrorInfo": "usageLimitExceeded"}),
                );
            }
            "signed out" => self.end(
                "failed",
                json!({"message": "Sign in.", "codexErrorInfo": "unauthorized"}),
            ),
            "die" => std::process::exit(3),
            text => self.say(text),
        }
    }

    fn approved(&mut self, result: &Value) {
        let Some(mut item) = self.waiting.take() else {
            return;
        };
        let accepted = result["decision"] == "accept";
        item["status"] = json!(if accepted { "completed" } else { "declined" });
        self.tell("item/completed", json!({"item": item}));
        self.say("ok");
    }

    fn handle(&mut self, message: &Value) {
        let id = &message["id"];
        let params = &message["params"];
        let answer = |result: Value| send(&json!({"id": id, "result": result}));
        match message["method"].as_str() {
            None => self.approved(&message["result"]),
            Some("initialize") => answer(json!({"userAgent": "fake"})),
            Some("config/read") => {
                // As asked: on macOS, `current_dir` gives another name of the same folder.
                let root = std::path::Path::new(params["cwd"].as_str().unwrap_or_default())
                    .join("user-root");
                answer(json!({"config": {"developer_instructions": "Mine.",
                    "sandbox_workspace_write": {"writable_roots": [root]}}}));
            }
            Some("skills/list") => answer(json!({"data": [{"skills": [
                {"name": "ask", "description": "Asks.", "path": "/s/ask", "enabled": true},
                {"name": "off", "description": "", "path": "/s/off", "enabled": false},
                {"name": "review", "description": "", "path": "/s/r", "enabled": true}]}]})),
            Some("account/rateLimits/read") => answer(json!({"rateLimits": {"limitId": "codex",
                "primary": {"usedPercent": 11, "windowDurationMins": 300,
                    "resetsAt": 2_900_000_000_i64}}})),
            Some("thread/start")
                if std::env::var_os("FAKE_CODEX_OLD").is_some()
                    && !params["config"]["agents.enabled"].is_null() =>
            {
                send(&json!({"id": id, "error": {"code": -32600, "message": "invalid type"}}));
            }
            Some("thread/start") => answer(opened(params)),
            Some("thread/resume") => {
                if let Some(gate) = std::env::var_os("FAKE_CODEX_HOLD_RESUME") {
                    let gate = std::path::Path::new(&gate);
                    while !gate.is_file() {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }
                answer(opened(params));
                self.turns = 5;
                self.count();
            }
            Some("turn/start")
                if params["sandboxPolicy"]["type"] == "workspaceWrite"
                    && std::env::var_os("FAKE_CODEX_REFUSE_RESTORE").is_some() =>
            {
                send(&json!({"id": id, "error": {"code": -32600, "message": "invalid sandbox"}}));
            }
            Some("turn/start") => {
                let started = self.start();
                answer(started);
                self.run(params);
            }
            Some("review/start") => {
                let started = self.start();
                answer(started);
                self.tell(
                    "item/agentMessage/delta",
                    json!({"itemId": "r", "delta": "{raw"}),
                );
                self.tell(
                    "item/completed",
                    json!({"item": {"type": "exitedReviewMode", "id": "x", "review": "fine"}}),
                );
                self.say("fine");
            }
            Some("thread/compact/start") => {
                self.start();
                answer(json!({}));
                self.tell("turn/started", json!({"turn": {"id": self.turn()}}));
                self.tell(
                    "item/completed",
                    json!({"item": {"type": "contextCompaction", "id": "z"}}),
                );
                self.end("completed", Value::Null);
            }
            Some("turn/steer") if params["input"][0]["text"] == "late" => {
                send(&json!({"id": id, "error": {"code": -32600, "message": "no active turn"}}));
                self.end("completed", Value::Null);
            }
            Some("turn/steer") => {
                answer(json!({"turnId": self.turn()}));
                self.read_by_codex(params);
                self.say("noted");
            }
            Some("turn/interrupt") => {
                answer(json!({}));
                self.count();
                self.end("interrupted", Value::Null);
            }
            Some(_) => {}
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    record(&json!({"args": args, "cwd": std::env::current_dir().ok()}));
    let mut server = Server::default();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if let Ok(message) = serde_json::from_str::<Value>(&line) {
            record(&message);
            server.handle(&message);
        }
    }
    record(&json!({"end": true}));
}
