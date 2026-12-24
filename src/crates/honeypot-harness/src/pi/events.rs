//! What Pi sends, turned into harness events.

use serde_json::{Value, json};

use super::session::PiSession;
use super::tools::translate;
use crate::acp::tool_names::is_honeypot_tool;
use crate::{ContextUse, HarnessEvent, TokenUsage, json_rpc, pictures};

/// The title of the dialog of our extension.
const PERMISSION: &str = "honeypot:permission";

impl PiSession {
    pub(super) async fn handle(&mut self, message: Value) {
        match message["type"].as_str().unwrap_or_default() {
            "response" => {
                let id = message["id"].as_str().unwrap_or_default().to_owned();
                self.command_answered(&id, &message).await;
                self.settle().await;
            }
            "extension_ui_request" => self.dialog(&message).await,
            "agent_start" => self.run_started().await,
            "agent_settled" => {
                self.run_settled().await;
                self.settle().await;
            }
            "message_start" if message["message"]["role"] == "user" => {
                self.unread.pop_front();
            }
            "message_update" => {
                let event = &message["assistantMessageEvent"];
                if event["type"] == "text_delta"
                    && let Some(text) = event["delta"].as_str().filter(|t| !t.is_empty())
                {
                    self.typed.push_str(text);
                    self.events.push_back(HarnessEvent::MessageDelta {
                        text: text.to_owned(),
                    });
                }
            }
            "message_end" if message["message"]["role"] == "assistant" => {
                self.answered(&message["message"]);
            }
            "tool_execution_start" => {
                let name = message["toolName"].as_str().unwrap_or("tool");
                let (name, input) = translate(name, &message["args"]);
                self.events.push_back(HarnessEvent::ToolCall {
                    id: text_of(&message["toolCallId"]),
                    name,
                    input,
                });
            }
            "tool_execution_end" => self.events.push_back(HarnessEvent::ToolResult {
                id: text_of(&message["toolCallId"]),
                output: message["result"]["content"].clone(),
                is_error: message["isError"] == true,
            }),
            "compaction_end" if message["result"].is_object() => {
                let number = |key: &str| message["result"][key].as_u64();
                self.events.push_back(HarnessEvent::Compacted {
                    tokens_before: number("tokensBefore"),
                    tokens_after: number("estimatedTokensAfter"),
                });
            }
            "extension_error" => {
                tracing::warn!(error = %message["error"], "an extension of Pi failed");
            }
            _ => {}
        }
    }

    /// The text typed so far, when Pi will not give the whole message.
    pub(super) fn flush_message(&mut self) {
        if !self.typed.is_empty() {
            let text = std::mem::take(&mut self.typed);
            self.events.push_back(HarnessEvent::Message { text });
        }
    }

    /// A whole message of the model.
    fn answered(&mut self, message: &Value) {
        let mut content = message["content"].clone();
        let blocks = content.as_array().into_iter().flatten();
        let text: String = blocks.filter_map(|block| block["text"].as_str()).collect();
        self.typed = text;
        let silent = self.typed.is_empty();
        self.flush_message();
        for image in pictures::take(&mut content) {
            self.events.push_back(HarnessEvent::Image { image });
        }

        let used = |key: &str| message["usage"][key].as_u64().unwrap_or(0);
        let read = used("input") + used("cacheRead") + used("cacheWrite");
        if read + used("output") > 0 {
            let total = self.turn.usage.get_or_insert_default();
            *total = TokenUsage {
                input_tokens: total.input_tokens + read,
                output_tokens: total.output_tokens + used("output"),
                cached_input_tokens: Some(
                    total.cached_input_tokens.unwrap_or(0) + used("cacheRead"),
                ),
            };
            self.events.push_back(HarnessEvent::ContextUse {
                context: ContextUse {
                    tokens: Some(used("totalTokens")).filter(|n| *n > 0),
                    window: self.window,
                },
            });
        }

        // Pi may try again after an error: the last message is the one that counts.
        self.turn.failure = match message["stopReason"].as_str() {
            Some("error") => {
                let error = message["errorMessage"].as_str();
                Some(error.unwrap_or("the model gave no answer").to_owned())
            }
            Some("length") if silent => Some(
                "the model stopped before it said anything: its context is too small, or full"
                    .to_owned(),
            ),
            _ => None,
        };
    }

    async fn dialog(&mut self, request: &Value) {
        let id = text_of(&request["id"]);
        let method = request["method"].as_str().unwrap_or_default();
        if !matches!(method, "select" | "confirm" | "input" | "editor") {
            return;
        }
        let call = request["message"].as_str().filter(|_| {
            method == "confirm" && request["title"] == PERMISSION && !self.turn.interrupting
        });
        let call = call.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let Some(call) = call.filter(|call| call["tool"].is_string()) else {
            // A dialog of another extension: HoneyPot has no screen for it.
            self.reply(&id, json!({"cancelled": true})).await;
            return;
        };
        let (tool, input) = translate(call["tool"].as_str().unwrap_or_default(), &call["input"]);
        if is_honeypot_tool(&tool) {
            self.reply(&id, json!({"confirmed": true})).await;
            return;
        }
        self.permissions.insert(id.clone());
        self.events.push_back(HarnessEvent::PermissionRequested {
            request_id: id,
            tool,
            input,
        });
    }

    pub(super) async fn on_closed(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.permissions.clear();
        self.flush_message();
        let code = json_rpc::exit_code(Some(&mut self.child)).await;
        self.events.push_back(HarnessEvent::Exited { code });
    }
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}
