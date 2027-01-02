//! What Codex sends, turned into harness events.

use jiff::Timestamp;
use serde_json::{Value, json};

use super::approvals::{self, Answer, Request};
use super::items;
use super::session::CodexSession;
use super::turns::Turn;
use crate::json_rpc::{Incoming, error_text, exit_code};
use crate::{ContextUse, HarnessEvent, PlanStatus, PlanStep, TokenUsage};

/// The messages being typed: id of the item, text so far.
pub(super) type Typing = Vec<(String, String)>;

impl CodexSession {
    pub(super) async fn handle(&mut self, message: Incoming) {
        match message {
            Incoming::Notification { method, params } => self.on_news(&method, &params).await,
            Incoming::Request { id, method, params } => self.on_request(id, &method, &params).await,
            Incoming::Response { id, result } => self.turn_answered(&id, result).await,
            Incoming::Closed => self.on_closed().await,
        }
    }

    async fn on_request(&mut self, id: Value, method: &str, params: &Value) {
        if self.closed {
            return;
        }
        let changes = params["itemId"].as_str().and_then(|i| self.changes.get(i));
        let changes = changes.map_or(&[][..], Vec::as_slice);
        let open = self.access.as_ref().is_some_and(|access| access.active)
            || self
                .asked
                .as_ref()
                .is_some_and(|turn| turn.access == Some(true));
        let written = match approvals::read(id.clone(), method, params, changes, open) {
            Request::Ask(approval) if self.no_tools.is_some() => {
                // Nothing to ask to anybody.
                let refused = self.reply(&id, approval.write(Answer::Deny)).await;
                let tool = approval.questions.front().map(|(tool, _)| tool.as_str());
                self.end_for_tool(tool.unwrap_or(method)).await;
                refused
            }
            Request::Ask(approval) => {
                self.ask_permission(approval);
                Ok(())
            }
            Request::Reply(result) => self.reply(&id, result).await,
            Request::Unknown => {
                let error =
                    json!({"code": -32601, "message": format!("method not found: {method}")});
                self.write(&json!({"id": id, "error": error})).await
            }
        };
        if let Err(e) = written {
            // The reader reports the end of the process.
            tracing::debug!(error = %e, "answering codex");
        }
    }

    async fn on_news(&mut self, method: &str, params: &Value) {
        if self.closed {
            return;
        }
        let item = &params["item"];
        if self.no_tools.as_ref().is_some_and(|no| no.forbids(item)) {
            let calls = items::calls(item);
            let tool = calls.first().map(|call| call.tool.as_str());
            let kind = item["type"].as_str().unwrap_or_default();
            return self.end_for_tool(tool.unwrap_or(kind)).await;
        }
        if method == "item/started" && item["type"] == "fileChange" {
            // Also those of its sub-agents: their approvals come here too.
            if let (Some(id), Some(changes)) = (item["id"].as_str(), item["changes"].as_array()) {
                self.changes.insert(id.to_owned(), changes.clone());
            }
        }
        if method == "account/rateLimits/updated" {
            let snapshot = &params["rateLimits"];
            if let Some(report) = super::limits::update(snapshot) {
                self.events.push_back(HarnessEvent::Limits { report });
            }
            return self.limits.update(snapshot);
        }
        // A sub-agent has a conversation of its own.
        if self.thread_id.is_empty() || params["threadId"] != self.thread_id.as_str() {
            return;
        }
        let turn = params["turnId"].as_str().or(params["turn"]["id"].as_str());
        if turn.is_some() && turn == self.over.as_deref() && method != "thread/tokenUsage/updated" {
            return;
        }
        match method {
            "turn/started" => {
                if let Some(turn) = params["turn"]["id"].as_str() {
                    self.turn_runs(turn).await;
                }
            }
            "turn/completed" => self.turn_ended(&params["turn"]).await,
            "item/started" => self.item_started(item),
            "item/completed" => self.item_completed(item),
            "item/agentMessage/delta" => {
                let text = params["delta"].as_str().unwrap_or_default();
                let id = params["itemId"].as_str().unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                match self.typing.iter_mut().find(|(other, _)| other == id) {
                    Some((_, typed)) => typed.push_str(text),
                    None => {
                        if self.typing.is_empty() {
                            id.clone_into(&mut self.shown);
                        }
                        self.typing.push((id.to_owned(), text.to_owned()));
                    }
                }
                // Two messages written at the same time would be mixed: the second one is said
                // when it is complete.
                if self.shown == id {
                    self.events.push_back(HarnessEvent::MessageDelta {
                        text: text.to_owned(),
                    });
                }
            }
            "turn/plan/updated" => {
                let steps = params["plan"].as_array().into_iter().flatten();
                self.events.push_back(HarnessEvent::Plan {
                    steps: steps.filter_map(plan_step).collect(),
                });
            }
            "thread/tokenUsage/updated" => {
                let running = matches!(self.turn, Turn::Running(_));
                let context = self.usage.update(&params["tokenUsage"], running);
                self.events.push_back(HarnessEvent::ContextUse { context });
            }
            _ => {}
        }
    }

    fn item_started(&mut self, item: &Value) {
        if !items::known_at_the_end(item) {
            self.emit_calls(item);
        }
    }

    fn emit_calls(&mut self, item: &Value) {
        let calls = items::calls(item);
        let id = item["id"].as_str().unwrap_or_default();
        if calls.is_empty() || !self.open_items.insert(id.to_owned()) {
            return;
        }
        for items::Call { id, tool, input } in calls {
            self.events.push_back(HarnessEvent::ToolCall {
                id,
                name: tool,
                input,
            });
        }
    }

    fn item_completed(&mut self, item: &Value) {
        let id = item["id"].as_str().unwrap_or_default();
        match item["type"].as_str().unwrap_or_default() {
            "userMessage" => self.landed(item),
            "agentMessage" | "plan" => {
                self.typing.retain(|(other, _)| other != id);
                self.say(item["text"].as_str().unwrap_or_default());
            }
            // A review types its answer, then gives it again as a message.
            "exitedReviewMode" => self.typing.clear(),
            "contextCompaction" => self.events.push_back(HarnessEvent::Compacted {
                tokens_before: self.usage.context,
                tokens_after: None,
            }),
            _ => {
                self.emit_calls(item);
                if !self.open_items.remove(id) {
                    return;
                }
                let items::Outcome { output, is_error } = items::outcome(item);
                let mut output = Some(output);
                for call in items::calls(item) {
                    // The files of a patch share one result: said once is enough.
                    let output = output.take().unwrap_or_else(|| json!(""));
                    self.events.push_back(HarnessEvent::ToolResult {
                        id: call.id,
                        output,
                        is_error,
                    });
                }
            }
        }
    }

    fn say(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.events.push_back(HarnessEvent::Message {
                text: text.to_owned(),
            });
        }
    }

    /// What was being typed when the turn ended is kept.
    pub(super) fn end_items(&mut self) {
        self.open_items.clear();
        for (_, text) in std::mem::take(&mut self.typing) {
            self.say(&text);
        }
    }

    async fn on_closed(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.approvals.clear();
        self.end_items();
        let code = exit_code(self.child.as_mut()).await;
        self.events.push_back(HarnessEvent::Exited { code });
    }
}

/// One entry of `turn/plan/updated`; `None` when it has no text.
fn plan_step(entry: &Value) -> Option<PlanStep> {
    let title = entry["step"].as_str()?;
    let status = match entry["status"].as_str() {
        Some("inProgress") => "in_progress",
        Some(status) => status,
        None => "",
    };
    (!title.trim().is_empty()).then(|| PlanStep {
        result: None,
        title: title.to_owned(),
        status: PlanStatus::from_wire(status),
    })
}

/// The tokens of the conversation.
#[derive(Debug, Default)]
pub(super) struct Usage {
    /// Since the beginning of the conversation.
    total: TokenUsage,
    /// The total before the running turn; unknown until the first report.
    before: Option<TokenUsage>,
    /// What the context holds.
    pub context: Option<u64>,
}

impl Usage {
    /// `running`: a turn runs. Otherwise Codex tells what a resumed conversation has used.
    fn update(&mut self, report: &Value, running: bool) -> ContextUse {
        let read = |part: &Value| TokenUsage {
            input_tokens: part["inputTokens"].as_u64().unwrap_or(0),
            output_tokens: part["outputTokens"].as_u64().unwrap_or(0),
            cached_input_tokens: part["cachedInputTokens"].as_u64(),
        };
        self.total = read(&report["total"]);
        let new = if running {
            read(&report["last"])
        } else {
            TokenUsage::default()
        };
        self.before
            .get_or_insert_with(|| difference(self.total, new));
        self.context = report["last"]["totalTokens"].as_u64().or(self.context);
        ContextUse {
            tokens: self.context,
            window: report["modelContextWindow"].as_u64(),
        }
    }

    /// The tokens of the turn that ends.
    pub(super) fn end_turn(&mut self) -> Option<TokenUsage> {
        // No report yet: what a resumed conversation has used is still unknown.
        let before = self.before.as_mut()?;
        let turn = difference(self.total, std::mem::replace(before, self.total));
        turn.counted()
    }
}

fn difference(now: TokenUsage, before: TokenUsage) -> TokenUsage {
    TokenUsage {
        input_tokens: now.input_tokens.saturating_sub(before.input_tokens),
        output_tokens: now.output_tokens.saturating_sub(before.output_tokens),
        cached_input_tokens: now
            .cached_input_tokens
            .map(|n| n.saturating_sub(before.cached_input_tokens.unwrap_or(0))),
    }
}

/// The limits of the account, as last reported. A report may leave a window out.
#[derive(Debug, Default)]
pub(super) struct Limits {
    primary: Value,
    secondary: Value,
}

impl Limits {
    fn update(&mut self, report: &Value) {
        for (kept, new) in [
            (&mut self.primary, &report["primary"]),
            (&mut self.secondary, &report["secondary"]),
        ] {
            if !new.is_null() {
                *kept = new.clone();
            }
        }
    }

    /// When the limits that are reached start again.
    fn resets_at(&self) -> Option<Timestamp> {
        [&self.primary, &self.secondary]
            .into_iter()
            .filter(|window| {
                window["usedPercent"]
                    .as_f64()
                    .is_some_and(|used| used >= 100.0)
            })
            .filter_map(|window| Timestamp::from_second(window["resetsAt"].as_i64()?).ok())
            .max()
    }

    /// The event of a turn that failed with `error`.
    pub(super) fn failure(&self, error: &Value) -> HarnessEvent {
        let mut message = error_text(error);
        if let Some(details) = error["additionalDetails"].as_str() {
            message = format!("{message} ({details})");
        }
        match error["codexErrorInfo"].as_str().unwrap_or_default() {
            "usageLimitExceeded"
            | "sessionBudgetExceeded"
            | "rateLimitExceeded"
            | "apiKeySpendLimitExceeded"
            | "projectSpendLimitExceeded"
            | "organizationSpendLimitExceeded"
            | "gatewaySpendLimitExceeded" => HarnessEvent::QuotaExhausted {
                resets_at: self.resets_at(),
            },
            "unauthorized" => HarnessEvent::SignedOut { message },
            _ => HarnessEvent::Error { message },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_counts_its_own_tokens() {
        let report = |total: u64, last: u64| {
            json!({"modelContextWindow": 1000,
                "total": {"inputTokens": total, "outputTokens": 1, "totalTokens": total + 1},
                "last": {"inputTokens": last, "outputTokens": 1, "totalTokens": last + 1}})
        };
        let spent = |input_tokens, output_tokens| {
            Some(TokenUsage {
                input_tokens,
                output_tokens,
                cached_input_tokens: None,
            })
        };
        // A resumed conversation: what came before is not counted.
        let mut usage = Usage::default();
        let context = usage.update(&report(500, 40), true);
        assert_eq!((context.tokens, context.window), (Some(41), Some(1000)));
        usage.update(&report(560, 60), true);
        assert_eq!(usage.end_turn(), spent(100, 1));
        usage.update(&report(570, 10), true);
        assert_eq!(usage.end_turn(), spent(10, 0));
        assert_eq!(usage.end_turn(), None);
        // The same when Codex says it before the first turn.
        let mut usage = Usage::default();
        usage.update(&report(500, 40), false);
        usage.update(&report(560, 60), true);
        assert_eq!(usage.end_turn(), spent(60, 0));
        // A turn that ended before any report hides nothing of what a resumed one had used.
        let mut usage = Usage::default();
        assert_eq!(usage.end_turn(), None);
        usage.update(&report(500, 40), true);
        assert_eq!(usage.end_turn(), spent(40, 1));
    }

    #[test]
    fn a_failure_says_what_the_human_can_do() {
        let mut limits = Limits::default();
        let window = |used: u64, at: i64| json!({"usedPercent": used, "resetsAt": at});
        limits.update(&json!({"primary": window(100, 1000), "secondary": window(40, 9000)}));
        limits.update(&json!({"primary": null}));
        let failure =
            |info: Value| limits.failure(&json!({"message": "No.", "codexErrorInfo": info}));
        assert_eq!(
            failure(json!("usageLimitExceeded")),
            HarnessEvent::QuotaExhausted {
                resets_at: Timestamp::from_second(1000).ok()
            }
        );
        let message = "No.".to_owned();
        assert_eq!(
            failure(json!("unauthorized")),
            HarnessEvent::SignedOut {
                message: message.clone()
            }
        );
        assert_eq!(
            failure(json!({"httpConnectionFailed": {}})),
            HarnessEvent::Error { message }
        );
    }
}
