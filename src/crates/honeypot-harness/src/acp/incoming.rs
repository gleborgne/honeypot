//! What the agent sends, turned into harness events.

use std::time::Duration;

use serde_json::{Value, json};

use super::commands::read_update;
use super::wire::Incoming;
use super::{AcpSession, PendingPermission};
use crate::{HarnessEvent, HarnessSession, PermissionDecision, PlanStatus, PlanStep, TokenUsage};

impl AcpSession {
    pub(super) async fn handle_incoming(&mut self, msg: Incoming, drop_updates: bool) {
        match msg {
            Incoming::Notification { method, params } => {
                if method == "session/update"
                    && !drop_updates
                    && let Some(update) = params.get("update")
                {
                    self.handle_update(update);
                }
            }
            Incoming::Request { id, method, params } => {
                if method == "session/request_permission" && !drop_updates {
                    self.handle_permission(id, &params).await;
                } else {
                    let reply = json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": {"code": -32601, "message": format!("method not found: {method}")}
                    });
                    let _ = self.write(&reply).await;
                }
            }
            Incoming::Response { id, result } => {
                if self.turn.is_some_and(|t| id == json!(t)) {
                    self.finish_turn(result).await;
                }
            }
            Incoming::Closed => self.on_closed().await,
        }
    }

    fn flush_message(&mut self) {
        if !self.message_buf.is_empty() {
            let text = std::mem::take(&mut self.message_buf);
            self.events.push_back(HarnessEvent::Message { text });
        }
    }

    fn handle_update(&mut self, update: &Value) {
        let str_of = |key: &str| update.get(key).and_then(Value::as_str);
        match str_of("sessionUpdate") {
            Some("agent_message_chunk") => {
                let content = update.get("content");
                if content.and_then(|c| c.get("type")).and_then(Value::as_str) == Some("text")
                    && let Some(text) = content.and_then(|c| c.get("text")).and_then(Value::as_str)
                    && !text.is_empty()
                {
                    self.turn_active = true;
                    self.message_buf.push_str(text);
                    self.events.push_back(HarnessEvent::MessageDelta {
                        text: text.to_owned(),
                    });
                }
            }
            Some("tool_call") => {
                self.turn_active = true;
                self.flush_message();
                let id = str_of("toolCallId").unwrap_or_default().to_owned();
                let (name, input) = match &self.options.tools {
                    Some(tools) => tools.translate(update),
                    None => (
                        str_of("title")
                            .or_else(|| str_of("name"))
                            .or_else(|| str_of("kind"))
                            .unwrap_or("tool")
                            .to_owned(),
                        update.get("rawInput").cloned().unwrap_or(Value::Null),
                    ),
                };
                self.events
                    .push_back(HarnessEvent::ToolCall { id, name, input });
                self.maybe_tool_result(update);
            }
            Some("tool_call_update") => {
                self.turn_active = true;
                self.maybe_tool_result(update);
            }
            Some("plan") => {
                // Not a message boundary: the text being typed is left alone.
                if let Some(entries) = update.get("entries").and_then(Value::as_array) {
                    self.events.push_back(HarnessEvent::Plan {
                        steps: entries.iter().filter_map(plan_step).collect(),
                    });
                }
            }
            Some("available_commands_update") => self.commands = read_update(update),
            _ => {}
        }
    }

    /// Emits a `ToolResult` when the update carries a terminal status.
    fn maybe_tool_result(&mut self, update: &Value) {
        let status = update.get("status").and_then(Value::as_str);
        if !matches!(status, Some("completed" | "failed")) {
            return;
        }
        let output = match update.get("rawOutput") {
            Some(v) if !v.is_null() => v.clone(),
            _ => update.get("content").cloned().unwrap_or(Value::Null),
        };
        self.events.push_back(HarnessEvent::ToolResult {
            id: update
                .get("toolCallId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            output,
            is_error: status == Some("failed"),
        });
    }

    async fn handle_permission(&mut self, rpc_id: Value, params: &Value) {
        let request_id = match &rpc_id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let tool_call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let field = |k: &str| tool_call.get(k).and_then(Value::as_str);
        let (tool, input) = match &self.options.tools {
            Some(tools) => tools.translate(&tool_call),
            None => (
                field("title")
                    .or_else(|| field("kind"))
                    .or_else(|| field("toolCallId"))
                    .unwrap_or("tool")
                    .to_owned(),
                tool_call.get("rawInput").cloned().unwrap_or(Value::Null),
            ),
        };
        let pre_approved = self
            .options
            .tools
            .as_ref()
            .is_some_and(|tools| tools.pre_approved(&tool, &input));
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        self.turn_active = true;
        self.flush_message();
        self.permissions
            .insert(request_id.clone(), PendingPermission { rpc_id, options });
        if pre_approved {
            // A write error means the agent is gone: the reader reports it.
            let _ = self
                .answer_permission(&request_id, PermissionDecision::Allow)
                .await;
            return;
        }
        self.events.push_back(HarnessEvent::PermissionRequested {
            request_id,
            tool,
            input,
        });
    }

    async fn finish_turn(&mut self, result: Result<Value, Value>) {
        self.flush_message();
        self.turn = None;
        if std::mem::take(&mut self.interrupting) {
            // Whatever the reason the agent gives, the human stopped this turn.
            let unread = self.queued.len();
            self.queued.clear();
            self.events.push_back(HarnessEvent::TurnStopped { unread });
            return;
        }
        match result {
            Ok(value) => {
                let usage = value.get("usage").and_then(|u| {
                    let get = |k: &str| u.get(k).and_then(Value::as_u64);
                    Some(TokenUsage {
                        input_tokens: get("inputTokens")?,
                        output_tokens: get("outputTokens")?,
                    })
                });
                let end_turn = value.get("stopReason").and_then(Value::as_str) == Some("end_turn");
                match &self.options.empty_turn_error {
                    Some(message) if end_turn && !self.turn_active => {
                        self.events.push_back(HarnessEvent::Error {
                            message: message.clone(),
                        });
                    }
                    _ => self.events.push_back(HarnessEvent::TurnCompleted { usage }),
                }
            }
            Err(err) => self.events.push_back(error_event(&err)),
        }
        if let Some(next) = self.queued.pop_front()
            && let Err(e) = self.start_prompt(next).await
        {
            self.events.push_back(HarnessEvent::Error {
                message: e.to_string(),
            });
        }
    }

    pub(super) async fn on_closed(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.turn = None;
        self.permissions.clear();
        let code = match &mut self.child {
            Some(child) => tokio::time::timeout(Duration::from_secs(2), child.wait())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|s| s.code()),
            None => None,
        };
        self.flush_message();
        self.events.push_back(HarnessEvent::Exited { code });
    }
}

/// One entry of a `plan` update; `None` when it has no content.
fn plan_step(entry: &Value) -> Option<PlanStep> {
    let title = entry.get("content").and_then(Value::as_str)?;
    let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
    (!title.trim().is_empty()).then(|| PlanStep {
        title: title.to_owned(),
        status: PlanStatus::from_wire(status),
    })
}

pub(super) fn error_text(err: &Value) -> String {
    let message = err.get("message").and_then(Value::as_str).unwrap_or("");
    match err.get("data") {
        Some(Value::String(s)) => format!("{message} ({s})"),
        Some(Value::Null) | None => message.to_owned(),
        Some(data) => format!("{message} ({data})"),
    }
}

fn error_event(err: &Value) -> HarnessEvent {
    let text = error_text(err);
    let lower = text.to_lowercase();
    const MARKERS: [&str; 6] = [
        "rate limit",
        "rate_limit",
        "quota",
        "usage limit",
        "too many requests",
        "429",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        let resets_at = err.get("data").and_then(|d| {
            d.get("resetsAt")
                .or_else(|| d.get("resets_at"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
        });
        HarnessEvent::QuotaExhausted { resets_at }
    } else {
        HarnessEvent::Error { message: text }
    }
}
