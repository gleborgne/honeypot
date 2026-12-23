//! Talking to an agent process: newline-delimited JSON-RPC over its stdio.
//!
//! Shared by the connectors whose CLI is a JSON-RPC server ([`crate::acp`], [`crate::codex`]).

use std::time::Duration;

use honeypot_process::{SpawnSpec, SupervisedChild};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::mpsc;

use crate::{HarnessError, SessionSpec};

/// Longest wait for a process that ended or was killed.
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// A decoded line coming from the agent.
#[derive(Debug)]
pub(crate) enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        result: Result<Value, Value>,
    },
    Closed,
}

fn decode(line: &[u8]) -> Option<Incoming> {
    let text = String::from_utf8_lossy(line);
    let value: Value = serde_json::from_str(text.trim()).ok()?;
    let obj = value.as_object()?;
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    if let Some(method) = obj.get("method").and_then(Value::as_str) {
        let method = method.to_owned();
        return Some(match obj.get("id") {
            Some(id) if !id.is_null() => Incoming::Request {
                id: id.clone(),
                method,
                params,
            },
            _ => Incoming::Notification { method, params },
        });
    }
    let id = obj.get("id")?.clone();
    let result = match obj.get("error") {
        Some(err) => Err(err.clone()),
        None => Ok(obj.get("result").cloned().unwrap_or(Value::Null)),
    };
    Some(Incoming::Response { id, result })
}

pub(crate) async fn read_loop(reader: impl AsyncRead + Unpin, tx: mpsc::UnboundedSender<Incoming>) {
    read_lines(reader, tx.clone(), decode).await;
    let _ = tx.send(Incoming::Closed);
}

/// Sends every line that `decode` reads. Closes `tx` at the end.
pub(crate) async fn read_lines<T>(
    reader: impl AsyncRead + Unpin,
    tx: mpsc::UnboundedSender<T>,
    decode: impl Fn(&[u8]) -> Option<T>,
) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                // Malformed lines are skipped, never fatal.
                if let Some(msg) = decode(&buf)
                    && tx.send(msg).is_err()
                {
                    return;
                }
            }
        }
    }
}

/// Writes one message. A broken pipe means the agent is gone.
pub(crate) async fn write_message(
    writer: &mut (impl AsyncWrite + Unpin + ?Sized),
    message: &Value,
) -> Result<(), HarnessError> {
    let mut line = serde_json::to_vec(message).map_err(|e| HarnessError::Script(e.to_string()))?;
    line.push(b'\n');
    let written = async {
        writer.write_all(&line).await?;
        writer.flush().await
    }
    .await;
    written.map_err(|e| match e.kind() {
        std::io::ErrorKind::BrokenPipe => HarnessError::Closed,
        _ => HarnessError::Io(e),
    })
}

/// The text of a JSON-RPC error object.
pub(crate) fn error_text(err: &Value) -> String {
    let message = err.get("message").and_then(Value::as_str).unwrap_or("");
    match err.get("data") {
        Some(Value::String(s)) => format!("{message} ({s})"),
        Some(Value::Null) | None => message.to_owned(),
        Some(data) => format!("{message} ({data})"),
    }
}

/// Launches an agent process in `spec.workdir` with `spec.env`. It goes through
/// [`honeypot_process`], so the whole tree (and the commands it runs) dies with HoneyPot
/// (§14).
pub(crate) fn spawn(
    program: &str,
    args: &[String],
    spec: &SessionSpec,
) -> Result<(SupervisedChild, ChildStdin, ChildStdout), HarnessError> {
    let mut process = SpawnSpec::new(program).args(args);
    if !spec.workdir.as_os_str().is_empty() {
        process = process.cwd(&spec.workdir);
    }
    for (key, value) in &spec.env {
        process = process.env(key, value);
    }
    let mut child =
        SupervisedChild::spawn(&process).map_err(|e| HarnessError::Spawn(e.to_string()))?;
    if let Some(stderr) = child.stderr.take() {
        drain_stderr(stderr);
    }
    match (child.stdin.take(), child.stdout.take()) {
        (Some(stdin), Some(stdout)) => Ok((child, stdin, stdout)),
        _ => Err(HarnessError::Spawn("stdio pipes unavailable".into())),
    }
}

/// Drains the agent's stderr (a full pipe would block it) into debug logs.
fn drain_stderr(stderr: ChildStderr) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::debug!(target: "honeypot_harness::agent", "{line}");
        }
    });
}

/// The exit code of a process whose output ended.
pub(crate) async fn exit_code(child: Option<&mut SupervisedChild>) -> Option<i32> {
    tokio::time::timeout(EXIT_WAIT, child?.wait())
        .await
        .ok()?
        .ok()?
        .code()
}

/// Ends a process whose input is closed: `grace` for a clean exit, then what is left of the
/// tree is killed (subprocesses may outlive the agent).
pub(crate) async fn end(child: &mut SupervisedChild, grace: Option<Duration>) {
    if let Some(grace) = grace {
        let _ = tokio::time::timeout(grace, child.wait()).await;
    }
    child.kill_tree();
    let _ = tokio::time::timeout(EXIT_WAIT, child.wait()).await;
}
