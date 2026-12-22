//! Lines of the agent's output decoded into JSON-RPC messages.

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::mpsc;

/// A decoded line coming from the agent.
#[derive(Debug)]
pub(super) enum Incoming {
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

pub(super) async fn read_loop(reader: impl AsyncRead + Unpin, tx: mpsc::UnboundedSender<Incoming>) {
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
    let _ = tx.send(Incoming::Closed);
}
