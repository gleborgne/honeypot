//! Which models a harness offers on this machine, and their effort levels.
//!
//! Each CLI is asked itself, so the list follows its version and the person's subscription.
//! **Never** an LLM call: no prompt is sent. The CLI runs in the temporary folder, never in a
//! repository, and is killed with everything it started once it has answered.
//!
//! | Harness | Question |
//! |---|---|
//! | Claude Code | `claude -p`, control request `initialize` |
//! | Codex | `codex app-server`, `model/list` and `config/read` |
//! | Antigravity | `agy acp`, the options of a new session |
//! | OpenCode | `opencode models` |
//! | Pi | `pi --mode rpc`, `get_available_models` and `get_state` |

mod answers;

use std::path::Path;
use std::time::Duration;

use honeypot_core::HarnessKind;
use honeypot_core::models::HarnessModels;
use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout};

/// Longest wait for the whole answer of a harness.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum ListError {
    /// The command is not on the `PATH`.
    #[error("`{0}` is not installed")]
    NotInstalled(&'static str),
    /// This harness has no list of models (the fake one, and an ACP agent HoneyPot does not
    /// know: the command is in the file of the agent).
    #[error("this harness has no list of models")]
    Unsupported,
    #[error("no answer after {} s", LIST_TIMEOUT.as_secs())]
    Timeout,
    #[error(transparent)]
    Process(#[from] honeypot_process::ProcessError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The CLI refused, stopped early, or gave an answer without any model.
    #[error("unexpected answer: {0}")]
    Answer(String),
}

/// The command of `kind`. `None`: HoneyPot does not know it (`acp`, `fake`).
fn program(kind: HarnessKind) -> Option<&'static str> {
    match kind {
        HarnessKind::Claude => Some("claude"),
        HarnessKind::Codex => Some("codex"),
        HarnessKind::Antigravity => Some("agy"),
        HarnessKind::Opencode => Some("opencode"),
        HarnessKind::Pi => Some("pi"),
        HarnessKind::Acp | HarnessKind::Fake => None,
    }
}

/// Is the command of `kind` on this machine? `true` when HoneyPot does not know the command.
pub fn is_installed(kind: HarnessKind) -> bool {
    program(kind).is_none_or(|program| find_program(program).is_some())
}

/// Asks the CLI of `kind` for its models.
pub async fn list(kind: HarnessKind) -> Result<HarnessModels, ListError> {
    let program = program(kind).ok_or(ListError::Unsupported)?;
    let path = find_program(program).ok_or(ListError::NotInstalled(program))?;
    list_with(kind, &path).await
}

/// Same as [`list`], with a given executable.
pub async fn list_with(kind: HarnessKind, program: &Path) -> Result<HarnessModels, ListError> {
    let spec = SpawnSpec::new(program).cwd(std::env::temp_dir());
    let ask = async {
        match kind {
            HarnessKind::Claude => claude(spec).await,
            HarnessKind::Codex => codex(spec).await,
            HarnessKind::Antigravity => antigravity(spec).await,
            HarnessKind::Opencode => opencode(spec).await,
            HarnessKind::Pi => pi(spec).await,
            HarnessKind::Acp | HarnessKind::Fake => Err(ListError::Unsupported),
        }
    };
    // Dropping the question kills the process tree, on a timeout too.
    let found = tokio::time::timeout(LIST_TIMEOUT, ask)
        .await
        .map_err(|_| ListError::Timeout)??;
    if found.models.is_empty() {
        return Err(ListError::Answer("no model".into()));
    }
    Ok(found)
}

/// A CLI that talks in JSON, one message per line.
pub(crate) struct Talk {
    // Holds the process: dropped, it is killed with its children.
    _child: SupervisedChild,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Talk {
    pub(crate) fn start(spec: &SpawnSpec) -> Result<Self, ListError> {
        let mut child = SupervisedChild::spawn(spec)?;
        drain_stderr(&mut child);
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(ListError::Answer("no pipe".into()));
        };
        Ok(Self {
            _child: child,
            stdin,
            lines: BufReader::new(stdout).lines(),
        })
    }

    pub(crate) async fn send(&mut self, message: Value) -> Result<(), ListError> {
        self.stdin
            .write_all(format!("{message}\n").as_bytes())
            .await?;
        Ok(self.stdin.flush().await?)
    }

    /// The first message `wanted` accepts; the others (notifications, logs) are skipped.
    pub(crate) async fn wait(
        &mut self,
        wanted: impl Fn(&Value) -> bool,
    ) -> Result<Value, ListError> {
        while let Some(line) = self.lines.next_line().await? {
            if let Ok(message) = serde_json::from_str::<Value>(&line)
                && wanted(&message)
            {
                return Ok(message);
            }
        }
        Err(ListError::Answer("it stopped before answering".into()))
    }

    /// A JSON-RPC request and its result.
    async fn call(&mut self, id: u64, method: &str, params: Value) -> Result<Value, ListError> {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        // A request of the CLI may carry the same id: only an answer has no method.
        let mut answer = self
            .wait(|m| m["id"] == id && m.get("method").is_none())
            .await?;
        match answer.get("error") {
            Some(error) => Err(ListError::Answer(error.to_string())),
            None => Ok(answer["result"].take()),
        }
    }
}

/// Reads the error output to nowhere, so that a talkative CLI never blocks on it.
fn drain_stderr(child: &mut SupervisedChild) {
    if let Some(mut stderr) = child.stderr.take() {
        tokio::spawn(async move {
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        });
    }
}

async fn claude(spec: SpawnSpec) -> Result<HarnessModels, ListError> {
    let spec = spec.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // Nothing of the person's setup runs for a list: no MCP server, no hook, no saved session.
        "--strict-mcp-config",
        "--no-session-persistence",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ]);
    let mut talk = Talk::start(&spec)?;
    talk.send(json!({"type": "control_request", "request_id": "models",
        "request": {"subtype": "initialize"}}))
        .await?;
    let answer = talk.wait(|m| m["type"] == "control_response").await?;
    Ok(answers::claude(&answer["response"]["response"]))
}

async fn codex(spec: SpawnSpec) -> Result<HarnessModels, ListError> {
    let mut talk = Talk::start(&spec.arg("app-server"))?;
    let client = json!({"clientInfo": {"name": "honeypot", "version": env!("CARGO_PKG_VERSION")}});
    talk.call(1, "initialize", client).await?;
    talk.send(json!({"jsonrpc": "2.0", "method": "initialized"}))
        .await?;
    let list = talk.call(2, "model/list", json!({"limit": 100})).await?;
    // Only tells which model is the person's default: the list is worth showing without it.
    let config = talk.call(3, "config/read", json!({})).await.ok();
    Ok(answers::codex(&list, config.as_ref()))
}

async fn antigravity(spec: SpawnSpec) -> Result<HarnessModels, ListError> {
    let mut talk = Talk::start(&spec.arg("acp"))?;
    let hello = json!({"protocolVersion": 1, "clientCapabilities": {}});
    talk.call(1, "initialize", hello).await?;
    let new = json!({"cwd": std::env::temp_dir(), "mcpServers": []});
    let session = talk.call(2, "session/new", new).await?;
    let choose = |model: &str| json!({"sessionId": session["sessionId"], "configId": "model", "value": model});
    let mut found = answers::antigravity(&session);
    // The levels shown are those of the current model: each model is chosen in turn.
    let mut id = 3;
    for model in &mut found.models {
        let options = talk
            .call(id, "session/set_config_option", choose(&model.id))
            .await;
        model.efforts = options.ok().map(|o| answers::antigravity_efforts(&o));
        id += 1;
    }
    if let Some(default) = &mut found.default {
        // Put back, in case the CLI remembers the last choice.
        let _ = talk
            .call(id, "session/set_config_option", choose(&default.id))
            .await;
        if let Some(model) = found.models.iter().find(|m| m.id == default.id) {
            *default = model.clone();
        }
    }
    Ok(found)
}

async fn opencode(spec: SpawnSpec) -> Result<HarnessModels, ListError> {
    let mut child = SupervisedChild::spawn(&spec.arg("models"))?;
    drop(child.stdin.take());
    drain_stderr(&mut child);
    let mut text = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_string(&mut text).await?;
    }
    Ok(answers::opencode(&text))
}

async fn pi(spec: SpawnSpec) -> Result<HarnessModels, ListError> {
    let mut talk = Talk::start(&spec.args(["--mode", "rpc", "--no-session"]))?;
    talk.send(json!({"id": "models", "type": "get_available_models"}))
        .await?;
    let list = talk.wait(|m| m["id"] == "models").await?;
    talk.send(json!({"id": "state", "type": "get_state"}))
        .await?;
    let state = talk.wait(|m| m["id"] == "state").await?;
    Ok(answers::pi(&list["data"], &state["data"]))
}
