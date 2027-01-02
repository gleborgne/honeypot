//! Parser for the `--output-format stream-json` lines of Claude Code.
//!
//! One line = one JSON object with a `type`. See the module docs of [`super`] for the
//! message shapes this parser relies on.

use jiff::Timestamp;
use serde_json::Value;

use super::background::Background;
use super::signed_out::is_signed_out;
use super::todo::TodoList;
use crate::{ContextUse, HarnessEvent, TokenUsage};

/// State carried between lines.
#[derive(Debug, Default)]
pub struct Parser {
    /// A quota event was already emitted for the current turn (the same limit is reported
    /// by `rate_limit_event`, by the assistant message and by the `result` line).
    quota_reported: bool,
    /// The main agent's to-do list, rebuilt from its to-do tool calls.
    todos: TodoList,
    /// Claude does not use the claude.ai sign-in: a refused key is an ordinary error.
    external_auth: bool,
    /// The sign-out was already reported for the current turn (like the quota).
    signed_out: bool,
    /// Model of the last message of the main agent.
    model: Option<String>,
    context: ContextUse,
    /// The window Claude works with, when it told: see [`Self::set_limit`].
    limit: Option<u64>,
    background: Background,
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tells whether Claude is authenticated by something else than its own sign-in.
    pub fn external_auth(mut self, external: bool) -> Self {
        self.external_auth = external;
        self
    }

    /// The window Claude measures its context against, which the person may have set lower than
    /// the one of the model. `None`: not known, the one of the model counts.
    pub fn set_limit(&mut self, limit: Option<u64>) -> Option<HarnessEvent> {
        self.limit = limit;
        let window = limit.filter(|limit| self.context.window != Some(*limit))?;
        self.context.window = Some(window);
        Some(HarnessEvent::ContextUse {
            context: self.context,
        })
    }

    /// Ids of the background commands that run now.
    pub fn background(&self) -> Vec<String> {
        self.background.running()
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
            Some("user") => self.user(&value),
            // What its sub-agents write is not said to the human.
            Some("stream_event") if is_main_agent(&value) => stream_event(&value),
            Some("stream_event") => Vec::new(),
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
            (Some("init"), Some(id)) => {
                self.on_model(v.get("model"));
                vec![HarnessEvent::SessionStarted {
                    session_id: id.to_owned(),
                }]
            }
            (Some("compact_boundary"), _) => {
                let tokens = |key: &str| {
                    v.get("compact_metadata")
                        .and_then(|m| m.get(key))
                        .and_then(Value::as_u64)
                };
                self.context.tokens = tokens("post_tokens");
                vec![HarnessEvent::Compacted {
                    tokens_before: tokens("pre_tokens"),
                    tokens_after: self.context.tokens,
                }]
            }
            _ => self.background.system_line(v),
        }
    }

    /// Another model has another window.
    fn on_model(&mut self, model: Option<&Value>) {
        let Some(model) = model.and_then(Value::as_str) else {
            return;
        };
        if self.model.as_deref() != Some(model) {
            self.context.window = self.limit;
            self.model = Some(model.to_owned());
        }
    }

    /// What the context holds after an answer of the main agent: all it read, and what it
    /// wrote.
    fn context_of_answer(&mut self, v: &Value) -> Option<HarnessEvent> {
        // Messages the CLI writes itself (errors) count no tokens.
        let usage = token_usage(v.pointer("/message/usage")?);
        if !is_main_agent(v) || usage.input_tokens == 0 {
            return None;
        }
        let before = self.context;
        self.on_model(v.pointer("/message/model"));
        self.context.tokens = Some(usage.input_tokens + usage.output_tokens);
        (self.context != before).then_some(HarnessEvent::ContextUse {
            context: self.context,
        })
    }

    /// The window of the model of the main agent, told at the end of a turn.
    fn context_of_result(&mut self, v: &Value) -> Option<HarnessEvent> {
        let models = v.get("modelUsage")?.as_object()?;
        let entry = match self.model.as_deref().and_then(|m| models.get(m)) {
            Some(entry) => entry,
            // One model only: it is the one of the main agent, under another name.
            None if models.len() == 1 => models.values().next()?,
            None => return None,
        };
        let window = entry.get("contextWindow").and_then(Value::as_u64)?;
        if window == 0 {
            return None;
        }
        let window = self.limit.map_or(window, |limit| limit.min(window));
        if self.context.window == Some(window) {
            return None;
        }
        self.context.window = Some(window);
        Some(HarnessEvent::ContextUse {
            context: self.context,
        })
    }

    fn assistant(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        let Some(content) = v.pointer("/message/content").and_then(Value::as_array) else {
            return out;
        };
        if is_error_message(v) {
            let text: String = content
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect();
            if is_signed_out(v, &text, self.external_auth) {
                self.sign_out(&mut out, &text);
                return out;
            }
        }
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
                        if is_main_agent(v) {
                            self.todos.tool_call(id, name, block.get("input"));
                        }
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
        out.extend(self.context_of_answer(v));
        out
    }

    fn sign_out(&mut self, out: &mut Vec<HarnessEvent>, text: &str) {
        if !self.signed_out {
            self.signed_out = true;
            out.push(HarnessEvent::SignedOut {
                message: text.to_owned(),
            });
        }
    }

    fn user(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        let Some(content) = v.pointer("/message/content").and_then(Value::as_array) else {
            // Replayed plain user text (`--replay-user-messages`): not an agent event.
            return out;
        };
        for block in content {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                continue;
            };
            let output = block.get("content").cloned().unwrap_or(Value::Null);
            let is_error = block
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            // Only calls of the main agent are tracked: other ids yield nothing.
            let plan = self.todos.tool_result(id, &output, is_error);
            out.push(HarnessEvent::ToolResult {
                id: id.to_owned(),
                output,
                is_error,
            });
            out.extend(plan.map(|steps| HarnessEvent::Plan { steps }));
        }
        out
    }

    fn result(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
        let subtype = v.get("subtype").and_then(Value::as_str).unwrap_or("");
        let text = v.get("result").and_then(Value::as_str).unwrap_or("");
        out.extend(self.context_of_result(v));
        if is_error && is_signed_out(v, text, self.external_auth) {
            self.sign_out(&mut out, text);
        }
        if std::mem::take(&mut self.signed_out) {
            // The turn is over, but not answered.
            return out;
        }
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
        let mut out: Vec<_> = info
            .and_then(super::limits::event)
            .map(|report| HarnessEvent::Limits { report })
            .into_iter()
            .collect();
        if info.and_then(|i| i.get("status")).and_then(Value::as_str) != Some("rejected") {
            return out;
        }
        let resets_at = info
            .and_then(|i| i.get("resetsAt"))
            .and_then(Value::as_i64)
            .and_then(|s| Timestamp::from_second(s).ok());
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
    // What a subagent is told is not a message of stdin.
    if v.get("parent_tool_use_id").is_some_and(|id| !id.is_null()) {
        return false;
    }
    // Lines Claude Code writes itself, such as the note after an interruption.
    if v.get("isSynthetic").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    match v.pointer("/message/content") {
        Some(Value::String(text)) => !is_interruption_note(text),
        Some(Value::Array(blocks)) => !blocks.iter().any(|b| {
            b.get("type").and_then(Value::as_str) == Some("tool_result")
                || b.get("text")
                    .and_then(Value::as_str)
                    .is_some_and(is_interruption_note)
        }),
        _ => false,
    }
}

fn is_interruption_note(text: &str) -> bool {
    text.starts_with("[Request interrupted by user")
}

/// Whether an `assistant` line is an error of the CLI and not words of the model.
fn is_error_message(v: &Value) -> bool {
    ["error", "api_error", "apiError"]
        .iter()
        .any(|key| v.get(key).is_some_and(|e| !e.is_null()))
}

/// Lines of Claude's own sub-agents carry the id of the tool call that started them.
fn is_main_agent(v: &Value) -> bool {
    v.get("parent_tool_use_id").is_none_or(Value::is_null)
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

/// Input tokens include cache creation and cache reads: everything the model consumed. A
/// `result` counts its own turn, without what Claude's sub-agents used.
fn token_usage(u: &Value) -> TokenUsage {
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    TokenUsage {
        input_tokens: n("input_tokens")
            + n("cache_creation_input_tokens")
            + n("cache_read_input_tokens"),
        output_tokens: n("output_tokens"),
        cached_input_tokens: u.get("cache_read_input_tokens").and_then(Value::as_u64),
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
    use crate::PlanStatus;

    fn parse_all(fixture: &str) -> Vec<HarnessEvent> {
        let mut p = Parser::new();
        fixture
            .lines()
            .flat_map(|l| p.parse_line(l))
            .filter(|e| !matches!(e, HarnessEvent::ContextUse { .. }))
            .collect()
    }

    #[test]
    fn what_a_sub_agent_types_is_not_said_by_the_agent() {
        let typed = |parent: Value| {
            let line = serde_json::json!({
                "type": "stream_event",
                "event": {
                    "type": "content_block_delta",
                    "delta": { "type": "text_delta", "text": "Hello" },
                },
                "parent_tool_use_id": parent,
            });
            Parser::new().parse_line(&line.to_string()).len()
        };
        assert_eq!((typed(Value::Null), typed("toolu_1".into())), (1, 0));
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
                        output_tokens: 45,
                        cached_input_tokens: Some(300),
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

    fn call(id: &str, name: &str, input: Value, parent: Value) -> String {
        serde_json::json!({
            "type": "assistant",
            "parent_tool_use_id": parent,
            "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": input}]},
        })
        .to_string()
    }

    fn answer(id: &str, content: Value, is_error: bool) -> String {
        serde_json::json!({
            "type": "user",
            "message": {"content": [{
                "type": "tool_result", "tool_use_id": id,
                "content": content, "is_error": is_error,
            }]},
        })
        .to_string()
    }

    type Plan = Vec<(String, PlanStatus)>;

    fn plan(steps: &[(&str, PlanStatus)]) -> Option<Plan> {
        Some(steps.iter().map(|(t, s)| ((*t).to_owned(), *s)).collect())
    }

    /// Runs a successful call of the main agent; returns the plan it produced, if any.
    fn run(p: &mut Parser, id: &str, name: &str, input: Value, result: Value) -> Option<Plan> {
        let called = p.parse_line(&call(id, name, input, Value::Null));
        assert!(matches!(called[..], [HarnessEvent::ToolCall { .. }]));
        match &p.parse_line(&answer(id, result, false))[..] {
            [HarnessEvent::ToolResult { .. }] => None,
            [
                HarnessEvent::ToolResult { .. },
                HarnessEvent::Plan { steps },
            ] => Some(steps.iter().map(|s| (s.title.clone(), s.status)).collect()),
            other => panic!("unexpected events {other:?}"),
        }
    }

    #[test]
    fn todo_write_gives_the_whole_list() {
        use PlanStatus::{Completed, InProgress, Pending};
        let mut p = Parser::new();
        let input = serde_json::json!({"todos": [
            {"content": "Read", "status": "completed", "activeForm": "Reading"},
            {"content": "Write", "status": "in_progress"},
            {"content": "", "status": "pending"},
            {"status": "pending"},
            {"content": "Test", "status": "weird"},
        ]});
        assert_eq!(
            run(&mut p, "t1", "TodoWrite", input, "ok".into()),
            plan(&[
                ("Read", Completed),
                ("Write", InProgress),
                ("Test", Pending)
            ])
        );
        let cleared = serde_json::json!({"todos": []});
        assert_eq!(
            run(&mut p, "t2", "TodoWrite", cleared, "ok".into()),
            plan(&[])
        );
        let odd = serde_json::json!({"todos": "nope"});
        assert_eq!(run(&mut p, "t3", "TodoWrite", odd, "ok".into()), None);
    }

    #[test]
    fn task_create_and_update_keep_the_list() {
        use PlanStatus::{Completed, InProgress, Pending};
        let mut p = Parser::new();
        let create = |subject: &str| serde_json::json!({"subject": subject, "description": "d"});
        let created = "Task #1 created successfully: A";
        assert_eq!(
            run(&mut p, "c1", "TaskCreate", create("A"), created.into()),
            plan(&[("A", Pending)])
        );
        // Result content as text blocks.
        let blocks = serde_json::json!([{"type": "text", "text": "Task #2 created successfully"}]);
        assert_eq!(
            run(&mut p, "c2", "TaskCreate", create("B"), blocks),
            plan(&[("A", Pending), ("B", Pending)])
        );
        let update = serde_json::json!({"taskId": "1", "status": "in_progress", "subject": "A2"});
        assert_eq!(
            run(&mut p, "u1", "TaskUpdate", update, "ok".into()),
            plan(&[("A2", InProgress), ("B", Pending)])
        );
        let update = serde_json::json!({"taskId": 2, "status": "completed"});
        assert_eq!(
            run(&mut p, "u2", "TaskUpdate", update, "ok".into()),
            plan(&[("A2", InProgress), ("B", Completed)])
        );
        let delete = serde_json::json!({"taskId": "1", "status": "deleted"});
        assert_eq!(
            run(&mut p, "u3", "TaskUpdate", delete, "ok".into()),
            plan(&[("B", Completed)])
        );
        // Unknown id, missing id, nothing of the list to change.
        for (id, input) in [
            (
                "u4",
                serde_json::json!({"taskId": "9", "status": "completed"}),
            ),
            ("u5", serde_json::json!({"status": "completed"})),
            ("u6", serde_json::json!({"taskId": "2", "owner": "me"})),
        ] {
            assert_eq!(
                run(&mut p, id, "TaskUpdate", input, "ok".into()),
                None,
                "{id}"
            );
        }
        let odd = "no id here".into();
        assert_eq!(run(&mut p, "c3", "TaskCreate", create("C"), odd), None);
        // A failed call changes nothing.
        let failed = serde_json::json!({"taskId": "2", "status": "pending"});
        p.parse_line(&call("u7", "TaskUpdate", failed, Value::Null));
        assert_eq!(p.parse_line(&answer("u7", "boom".into(), true)).len(), 1);
    }

    #[test]
    fn sub_agent_todo_calls_are_ignored() {
        let mut p = Parser::new();
        for (id, name, input) in [
            (
                "s1",
                "TodoWrite",
                serde_json::json!({"todos": [{"content": "x"}]}),
            ),
            ("s2", "TaskCreate", serde_json::json!({"subject": "x"})),
        ] {
            let called = p.parse_line(&call(id, name, input, "toolu_parent".into()));
            assert!(matches!(called[..], [HarnessEvent::ToolCall { .. }]));
            let result = "Task #1 created successfully: x".into();
            assert_eq!(p.parse_line(&answer(id, result, false)).len(), 1);
        }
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
