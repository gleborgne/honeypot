//! Parser for the `--output-format stream-json` lines of Claude Code.
//!
//! One line = one JSON object with a `type`. See the module docs of [`super`] for the
//! message shapes this parser relies on.

use jiff::Timestamp;
use serde_json::Value;

use crate::{HarnessEvent, TokenUsage};

/// State carried between lines.
#[derive(Debug, Default)]
pub struct Parser {
    /// A quota event was already emitted for the current turn (the same limit is reported
    /// by `rate_limit_event`, by the assistant message and by the `result` line).
    quota_reported: bool,
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Translates one stdout line into zero or more events. Never fails: blank, non-JSON
    /// and unknown lines are ignored (debug log only).
    pub fn parse_line(&mut self, line: &str) -> Vec<HarnessEvent> {
        let line = line.trim();
        if line.is_empty() {
            return Vec::new();
        }
        let value: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!(error = %e, "claude: ignoring non-JSON line");
                return Vec::new();
            }
        };
        match value.get("type").and_then(Value::as_str) {
            Some("system") => self.system(&value),
            Some("assistant") => self.assistant(&value),
            Some("user") => user(&value),
            Some("stream_event") => stream_event(&value),
            Some("result") => self.result(&value),
            Some("rate_limit_event") => self.rate_limit(&value),
            other => {
                tracing::debug!(kind = ?other, "claude: ignoring unknown line type");
                Vec::new()
            }
        }
    }

    fn system(&mut self, v: &Value) -> Vec<HarnessEvent> {
        match (
            v.get("subtype").and_then(Value::as_str),
            v.get("session_id").and_then(Value::as_str),
        ) {
            (Some("init"), Some(id)) => vec![HarnessEvent::SessionStarted {
                session_id: id.to_owned(),
            }],
            _ => {
                tracing::debug!("claude: ignoring system line");
                Vec::new()
            }
        }
    }

    fn assistant(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        let Some(content) = v.pointer("/message/content").and_then(Value::as_array) else {
            return out;
        };
        let errored_with_quota = v.get("error").and_then(Value::as_str) == Some("rate_limit");
        for block in content {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                    if text.is_empty() {
                        continue;
                    }
                    if errored_with_quota || is_quota_text(text) {
                        self.quota(&mut out, parse_reset(text));
                    } else {
                        out.push(HarnessEvent::Message {
                            text: text.to_owned(),
                        });
                    }
                }
                Some("tool_use") => {
                    if let (Some(id), Some(name)) = (
                        block.get("id").and_then(Value::as_str),
                        block.get("name").and_then(Value::as_str),
                    ) {
                        out.push(HarnessEvent::ToolCall {
                            id: id.to_owned(),
                            name: name.to_owned(),
                            input: block.get("input").cloned().unwrap_or(Value::Null),
                        });
                    }
                }
                // Thinking blocks and others are not part of the HoneyPot contract.
                _ => {}
            }
        }
        out
    }

    fn result(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
        let subtype = v.get("subtype").and_then(Value::as_str).unwrap_or("");
        let text = v.get("result").and_then(Value::as_str).unwrap_or("");
        let already = std::mem::take(&mut self.quota_reported);
        if is_error && (already || is_quota_text(text)) {
            if !already {
                out.push(HarnessEvent::QuotaExhausted {
                    resets_at: parse_reset(text),
                });
            }
            // The turn is over, but a quota stop is not a normal completion.
            return out;
        }
        if is_error || subtype.starts_with("error") {
            let detail = if text.is_empty() { subtype } else { text };
            out.push(HarnessEvent::Error {
                message: format!("claude turn failed ({subtype}): {detail}"),
            });
        }
        out.push(HarnessEvent::TurnCompleted {
            usage: v.get("usage").map(token_usage),
        });
        out
    }

    fn rate_limit(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let info = v.get("rate_limit_info");
        if info.and_then(|i| i.get("status")).and_then(Value::as_str) != Some("rejected") {
            return Vec::new();
        }
        let resets_at = info
            .and_then(|i| i.get("resetsAt"))
            .and_then(Value::as_i64)
            .and_then(|s| Timestamp::from_second(s).ok());
        let mut out = Vec::new();
        self.quota(&mut out, resets_at);
        out
    }

    fn quota(&mut self, out: &mut Vec<HarnessEvent>, resets_at: Option<Timestamp>) {
        if !self.quota_reported {
            self.quota_reported = true;
            out.push(HarnessEvent::QuotaExhausted { resets_at });
        }
    }
}

/// Whether a stdout line is a user message replayed by `--replay-user-messages` (a `user`
/// line without any `tool_result` block): Claude has read that stdin message.
pub fn is_replayed_user_message(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
        return false;
    };
    if v.get("type").and_then(Value::as_str) != Some("user") {
        return false;
    }
    match v.pointer("/message/content") {
        Some(Value::String(_)) => true,
        Some(Value::Array(blocks)) => !blocks
            .iter()
            .any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")),
        _ => false,
    }
}

fn user(v: &Value) -> Vec<HarnessEvent> {
    let Some(content) = v.pointer("/message/content").and_then(Value::as_array) else {
        // Replayed plain user text (`--replay-user-messages`): not an agent event.
        return Vec::new();
    };
    content
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
        .filter_map(|b| {
            Some(HarnessEvent::ToolResult {
                id: b.get("tool_use_id")?.as_str()?.to_owned(),
                output: b.get("content").cloned().unwrap_or(Value::Null),
                is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

fn stream_event(v: &Value) -> Vec<HarnessEvent> {
    let Some(event) = v.get("event") else {
        return Vec::new();
    };
    if event.get("type").and_then(Value::as_str) != Some("content_block_delta") {
        return Vec::new();
    }
    match (
        event.pointer("/delta/type").and_then(Value::as_str),
        event.pointer("/delta/text").and_then(Value::as_str),
    ) {
        (Some("text_delta"), Some(text)) if !text.is_empty() => vec![HarnessEvent::MessageDelta {
            text: text.to_owned(),
        }],
        _ => Vec::new(),
    }
}

/// Input tokens include cache creation and cache reads: everything the model consumed.
fn token_usage(u: &Value) -> TokenUsage {
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    TokenUsage {
        input_tokens: n("input_tokens")
            + n("cache_creation_input_tokens")
            + n("cache_read_input_tokens"),
        output_tokens: n("output_tokens"),
    }
}

fn is_quota_text(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("usage limit reached")
        || t.contains("hit your limit")
        || t.contains("5-hour limit reached")
        || t.contains("weekly limit reached")
        || t.contains("rate limit")
}

/// Extracts a reset instant when the text carries one in an unambiguous form:
/// `...limit reached|1760000000` (epoch seconds, legacy format). Clock-time forms such as
/// `resets 3pm` have no date or reliable timezone, so they yield `None`.
fn parse_reset(text: &str) -> Option<Timestamp> {
    let (_, tail) = text.rsplit_once('|')?;
    let secs: i64 = tail.trim().parse().ok()?;
    Timestamp::from_second(secs).ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn parse_all(fixture: &str) -> Vec<HarnessEvent> {
        let mut p = Parser::new();
        fixture.lines().flat_map(|l| p.parse_line(l)).collect()
    }

    #[test]
    fn simple_turn() {
        let events = parse_all(include_str!(
            "../../tests/fixtures/claude_simple_turn.jsonl"
        ));
        assert_eq!(
            events,
            vec![
                HarnessEvent::SessionStarted {
                    session_id: "9f1c2b7e-0000-4000-8000-000000000001".into()
                },
                HarnessEvent::Message {
                    text: "I will read the file first.".into()
                },
                HarnessEvent::ToolCall {
                    id: "toolu_01A".into(),
                    name: "Read".into(),
                    input: serde_json::json!({"file_path": "/work/README.md"}),
                },
                HarnessEvent::ToolResult {
                    id: "toolu_01A".into(),
                    output: serde_json::json!("# Demo\n"),
                    is_error: false,
                },
                HarnessEvent::Message {
                    text: "The README is titled Demo.".into()
                },
                HarnessEvent::TurnCompleted {
                    usage: Some(TokenUsage {
                        input_tokens: 120 + 10 + 300,
                        output_tokens: 45
                    })
                },
            ]
        );
    }

    #[test]
    fn partial_deltas() {
        let events = parse_all(include_str!("../../tests/fixtures/claude_partial.jsonl"));
        let deltas: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                HarnessEvent::MessageDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, ["Hel", "lo"]);
        assert!(events.contains(&HarnessEvent::Message {
            text: "Hello".into()
        }));
    }

    #[test]
    fn quota_is_reported_once_with_reset() {
        let events = parse_all(include_str!("../../tests/fixtures/claude_quota.jsonl"));
        let quotas: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, HarnessEvent::QuotaExhausted { .. }))
            .collect();
        assert_eq!(quotas.len(), 1);
        assert_eq!(
            quotas[0],
            &HarnessEvent::QuotaExhausted {
                resets_at: Some(Timestamp::from_second(1_900_000_000).unwrap())
            }
        );
        assert!(!events.iter().any(|e| matches!(
            e,
            HarnessEvent::TurnCompleted { .. } | HarnessEvent::Message { .. }
        )));
    }

    #[test]
    fn legacy_pipe_epoch_text() {
        let line = r#"{"type":"result","subtype":"success","is_error":true,"result":"Claude AI usage limit reached|1900000000"}"#;
        let events = Parser::new().parse_line(line);
        assert_eq!(
            events,
            vec![HarnessEvent::QuotaExhausted {
                resets_at: Some(Timestamp::from_second(1_900_000_000).unwrap())
            }]
        );
    }

    #[test]
    fn failed_turn_reports_error_then_completes() {
        let line = r#"{"type":"result","subtype":"error_max_turns","is_error":true,"usage":{"input_tokens":1,"output_tokens":2}}"#;
        let events = Parser::new().parse_line(line);
        assert!(matches!(events[0], HarnessEvent::Error { .. }));
        assert!(matches!(events[1], HarnessEvent::TurnCompleted { .. }));
    }

    #[test]
    fn garbage_is_ignored() {
        let mut p = Parser::new();
        for line in [
            "",
            "   ",
            "not json",
            "{\"type\":\"mystery\"}",
            "{}",
            "[1,2]",
            "{\"type\":\"assistant\"}",
            "{\"type\":\"system\",\"subtype\":\"hook_started\"}",
        ] {
            assert!(p.parse_line(line).is_empty(), "{line}");
        }
    }
}
