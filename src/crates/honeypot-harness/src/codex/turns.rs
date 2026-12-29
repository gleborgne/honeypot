//! The turns of a conversation: starting one, adding a message to it, stopping it.
//!
//! A message sent during a turn is given to it (`turn/steer`). Codex says it read a message by
//! an item that carries our id; one it did not read before the end of the turn starts the next.

use serde_json::{Value, json};

use super::session::CodexSession;
use crate::{HarnessError, HarnessEvent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Turn {
    Idle,
    /// Asked for; Codex has not named it yet.
    Starting,
    Running(String),
}

/// What a message of the human asks for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Action {
    /// The `input` of a turn.
    Say(Vec<Value>),
    Compact,
    /// With instructions, or of the changes not committed yet.
    Review(Option<String>),
}

/// A message Codex has not read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sent {
    id: String,
    action: Action,
    /// Given to the running turn.
    steered: bool,
}

pub(super) struct Started {
    request: u64,
    ids: Vec<String>,
    pub(super) access: Option<bool>,
}

impl CodexSession {
    pub(super) async fn submit(&mut self, action: Action) -> Result<(), HarnessError> {
        self.unread.push_back(Sent {
            id: uuid::Uuid::new_v4().to_string(),
            action,
            steered: false,
        });
        match self.turn {
            Turn::Idle => self.start_turn().await,
            Turn::Starting => Ok(()),
            Turn::Running(_) => self.steer().await,
        }
    }

    /// Starts a turn with the messages that wait, if any.
    pub(super) async fn start_turn(&mut self) -> Result<(), HarnessError> {
        let Some(first) = self.unread.front() else {
            return Ok(());
        };
        let takes_settings = matches!(first.action, Action::Say(_));
        while self.resuming.is_some()
            || self
                .access
                .as_ref()
                .is_some_and(|access| access.needs_resume(takes_settings))
        {
            self.resume_for_access().await?;
        }
        let first = &self.unread[0];
        let thread = json!(self.thread_id);
        let mut ids = vec![first.id.clone()];
        let mut access_change = None;
        let (method, params) = match &first.action {
            Action::Compact => ("thread/compact/start", json!({"threadId": thread})),
            Action::Review(instructions) => {
                let target = match instructions {
                    Some(text) => json!({"type": "custom", "instructions": text}),
                    None => json!({"type": "uncommittedChanges"}),
                };
                (
                    "review/start",
                    json!({"threadId": thread, "target": target}),
                )
            }
            Action::Say(_) => {
                ids.clear();
                let mut input = Vec::new();
                for sent in &self.unread {
                    let Action::Say(said) = &sent.action else {
                        break;
                    };
                    ids.push(sent.id.clone());
                    input.extend(said.iter().cloned());
                }
                let mut params = json!({"threadId": thread, "input": input,
                    "clientUserMessageId": ids[0]});
                if let Some(model) = self.settings.model.take() {
                    params["model"] = json!(model);
                }
                if let Some(effort) = self.settings.effort.take() {
                    params["effort"] = json!(effort);
                }
                if let Some(access) = &self.access {
                    access_change = access.turn_params(&mut params);
                }
                if self.no_tools.is_some() {
                    // No place to work in: no tool can reach a file or run a command.
                    params["environments"] = json!([]);
                }
                ("turn/start", params)
            }
        };
        let request = self.ask(method, params).await?;
        self.asked = Some(Started {
            request,
            ids,
            access: access_change,
        });
        self.turn = Turn::Starting;
        Ok(())
    }

    /// Gives the running turn the messages that wait. A command waits for the end of the turn,
    /// and so does what was written after it.
    async fn steer(&mut self) -> Result<(), HarnessError> {
        let Turn::Running(turn) = &self.turn else {
            return Ok(());
        };
        let turn = turn.clone();
        let mut requests = Vec::new();
        for sent in &mut self.unread {
            let Action::Say(input) = &sent.action else {
                break;
            };
            let starts = self
                .asked
                .as_ref()
                .is_some_and(|asked| asked.ids.contains(&sent.id));
            if !starts && !std::mem::replace(&mut sent.steered, true) {
                requests.push(json!({"threadId": self.thread_id, "expectedTurnId": turn,
                    "clientUserMessageId": sent.id, "input": input}));
            }
        }
        for params in requests {
            // Refused (a review takes no message, the turn just ended): the message still
            // waits, and starts the next turn.
            self.ask("turn/steer", params).await?;
        }
        Ok(())
    }

    /// Stops the running turn, when Codex named it.
    pub(super) async fn interrupt_turn(&mut self) -> Result<(), HarnessError> {
        if let Turn::Running(turn) = &self.turn {
            let params = json!({"threadId": self.thread_id, "turnId": turn});
            self.ask("turn/interrupt", params).await?;
        }
        Ok(())
    }

    /// The answer to the request that starts a turn.
    pub(super) async fn turn_answered(&mut self, request: &Value, result: Result<Value, Value>) {
        let Some(started) = self.asked.take_if(|asked| *request == json!(asked.request)) else {
            if let Err(error) = result {
                tracing::debug!(%request, %error, "refused by codex");
            }
            return;
        };
        if result.is_err() && started.access == Some(false) && !self.interrupting {
            // Codex refused to restore the previous settings. Stop this process before
            // retrying the unread turn under the user's settings.
            self.rest();
            let resumed = match self.resume_for_access().await {
                Ok(()) => self.start_turn().await,
                Err(error) => Err(error),
            };
            if let Err(error) = resumed {
                self.fail(&json!({"message": error.to_string()})).await;
            }
            return;
        }
        self.unread.retain(|sent| !started.ids.contains(&sent.id));
        match result {
            Ok(value) => {
                if let (Some(access), Some(active)) = (&mut self.access, started.access) {
                    access.active = active;
                }
                if let Some(turn) = value["turn"]["id"].as_str() {
                    self.turn_runs(turn).await;
                }
            }
            Err(error) => self.fail(&error).await,
        }
    }

    /// Codex named the turn that runs.
    pub(super) async fn turn_runs(&mut self, turn: &str) {
        if matches!(self.turn, Turn::Running(_)) {
            return;
        }
        self.turn = Turn::Running(turn.to_owned());
        let next = if self.interrupting {
            self.interrupt_turn().await
        } else {
            self.steer().await
        };
        if let Err(e) = next {
            // The reader reports the end of the process.
            tracing::debug!(error = %e, "writing to codex");
        }
    }

    /// Codex read a message.
    pub(super) fn landed(&mut self, item: &Value) {
        let at = match item["clientId"].as_str() {
            Some(id) => self.unread.iter().position(|sent| sent.id == id),
            None => self.unread.iter().position(
                |sent| matches!(&sent.action, Action::Say(said) if same_text(said, &item["content"])),
            ),
        };
        if let Some(at) = at {
            self.unread.remove(at);
        }
    }

    /// The end of the running turn, as `turn/completed` tells it.
    pub(super) async fn turn_ended(&mut self, turn: &Value) {
        if self.turn == Turn::Idle {
            return;
        }
        self.over = turn["id"].as_str().map(str::to_owned);
        self.end_items();
        let status = turn["status"].as_str().unwrap_or_default();
        if std::mem::take(&mut self.interrupting) {
            // Whatever the reason Codex gives, the human stopped this turn.
            self.rest();
            self.usage.end_turn();
            let unread = std::mem::take(&mut self.unread).len();
            self.events.push_back(HarnessEvent::TurnStopped { unread });
            return;
        }
        match status {
            "failed" => self.fail(&turn["error"]).await,
            "interrupted" => {
                self.fail(&json!({"message": "codex interrupted the turn"}))
                    .await;
            }
            _ => {
                self.rest();
                if self.unread.is_empty() {
                    let usage = self.usage.end_turn();
                    self.events.push_back(HarnessEvent::TurnCompleted { usage });
                } else if let Err(e) = self.start_turn().await {
                    self.events.push_back(HarnessEvent::Error {
                        message: e.to_string(),
                    });
                }
            }
        }
    }

    /// No turn runs any more.
    fn rest(&mut self) {
        self.turn = Turn::Idle;
        self.asked = None;
        self.approvals.clear();
        self.changes.clear();
    }

    /// The turn failed: its messages have no answer. The caller decides whether to send them
    /// again.
    async fn fail(&mut self, error: &Value) {
        self.rest();
        // The next turn does not pay for this one.
        self.usage.end_turn();
        self.unread.clear();
        let event = if std::mem::take(&mut self.interrupting) {
            HarnessEvent::TurnStopped { unread: 0 }
        } else {
            self.limits.failure(error)
        };
        self.events.push_back(event);
    }
}

fn same_text(sent: &[Value], read: &Value) -> bool {
    let text = |items: &[Value]| -> Vec<String> {
        let texts = items.iter().filter_map(|item| item["text"].as_str());
        texts.map(str::to_owned).collect()
    };
    text(sent) == text(read.as_array().map_or(&[][..], Vec::as_slice))
}
