//! The turns of a session: from a message to the moment nothing is left to answer.
//!
//! Pi has runs, not turns: a message starts one, or joins the one that runs. A turn of HoneyPot
//! ends when no run is active and every message was read, or refused.

use serde_json::{Value, json};

use super::session::PiSession;
use crate::{HarnessError, HarnessEvent, TokenUsage, UserMessage, failures};

/// What a message of the human asks for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Action {
    Say(UserMessage),
    /// With instructions, or not.
    Compact(Option<String>),
}

/// What Pi said of a message it has not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Given {
    /// Nothing yet.
    Sent,
    /// A run starts with it.
    Started,
    /// It joins the run.
    Queued,
}

/// A message Pi has not read.
#[derive(Debug)]
pub(super) struct Unread {
    pub id: String,
    pub message: UserMessage,
    pub given: Given,
}

/// What the running turn did so far.
#[derive(Debug, Default)]
pub(super) struct Turn {
    /// Something was asked, or a run started: its end is to be told. Pi answers some commands,
    /// as `abort`, after the end of the run.
    pub open: bool,
    /// Between `agent_start` and `agent_settled`.
    pub running: bool,
    /// The human stops it.
    pub interrupting: bool,
    /// The id of the `compact` command that runs.
    pub compacting: Option<String>,
    /// Why the last answer of the model is not one.
    pub failure: Option<String>,
    pub usage: Option<TokenUsage>,
}

impl PiSession {
    /// Whether the turn goes on.
    pub(super) fn is_busy(&self) -> bool {
        // Once stopped, a message still in the queue is not read any more.
        let waits = |m: &Unread| !self.turn.interrupting || m.given != Given::Queued;
        self.turn.running || self.turn.compacting.is_some() || self.unread.iter().any(waits)
    }

    pub(super) async fn submit(&mut self, action: Action) -> Result<(), HarnessError> {
        let alone = matches!(action, Action::Compact(_)) && self.is_busy();
        if alone || self.turn.compacting.is_some() || !self.later.is_empty() {
            self.later.push_back(action);
            return Ok(());
        }
        self.perform(action).await
    }

    async fn perform(&mut self, action: Action) -> Result<(), HarnessError> {
        self.turn.open = true;
        match action {
            Action::Say(message) => self.say(message).await,
            Action::Compact(instructions) => {
                let mut command = json!({"type": "compact"});
                if let Some(text) = instructions {
                    command["customInstructions"] = json!(text);
                }
                self.turn.compacting = Some(self.command(command).await?);
                Ok(())
            }
        }
    }

    async fn say(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let mut command = json!({"type": "prompt", "message": message.text,
            "streamingBehavior": "steer"});
        if !message.images.is_empty() {
            let images = message.images.iter().map(|image| {
                json!({"type": "image", "data": image.base64(), "mimeType": image.media_type})
            });
            command["images"] = images.collect();
        }
        let id = self.command(command).await?;
        self.unread.push_back(Unread {
            id,
            message,
            given: Given::Sent,
        });
        Ok(())
    }

    /// The answer to a `prompt` or `compact` command.
    pub(super) async fn command_answered(&mut self, id: &str, answer: &Value) {
        let refused = (answer["success"] == false).then(|| {
            answer["error"]
                .as_str()
                .unwrap_or("refused by Pi")
                .to_owned()
        });
        if self.turn.compacting.as_deref() == Some(id) {
            self.turn.compacting = None;
            self.turn.failure = refused;
            return;
        }
        let Some(at) = self.unread.iter().position(|m| m.id == id) else {
            return;
        };
        match (refused, answer["data"]["disposition"].as_str()) {
            (Some(error), _) => {
                self.unread.remove(at);
                self.turn.failure = Some(error);
            }
            // A command of an extension: it is done.
            (None, Some("handled")) => {
                self.unread.remove(at);
            }
            (None, Some("queued")) => {
                self.unread[at].given = Given::Queued;
                if self.turn.interrupting {
                    self.halt().await;
                }
            }
            (None, _) => self.unread[at].given = Given::Started,
        }
    }

    pub(super) async fn run_started(&mut self) {
        self.turn.open = true;
        self.turn.running = true;
        if self.turn.interrupting {
            self.halt().await;
        }
    }

    pub(super) async fn run_settled(&mut self) {
        self.turn.running = false;
        // The run they started is over: nobody will read them.
        if self.turn.interrupting {
            for message in &mut self.unread {
                if message.given == Given::Started {
                    message.given = Given::Queued;
                }
            }
            return;
        }
        self.unread.retain(|m| m.given != Given::Started);
        // Came too late for the run, and Pi does not start another one for them.
        if self.unread.iter().any(|m| m.given == Given::Queued) {
            let _ = self.command(json!({"type": "clear_queue"})).await;
            for left in std::mem::take(&mut self.unread) {
                if left.given == Given::Queued {
                    let _ = self.say(left.message).await;
                } else {
                    self.unread.push_back(left);
                }
            }
        }
    }

    /// Stops the run. The queue goes first: `abort` would go on with it.
    pub(super) async fn halt(&mut self) {
        // A write error means Pi is gone: the reader reports it.
        let _ = self.command(json!({"type": "clear_queue"})).await;
        let _ = self.command(json!({"type": "abort"})).await;
    }

    /// Ends the turn if nothing is left to do, or goes on with what waited.
    pub(super) async fn settle(&mut self) {
        if self.closed || !self.turn.open || self.is_busy() {
            return;
        }
        self.flush_message();
        let turn = std::mem::take(&mut self.turn);
        if turn.interrupting {
            let unread = self.unread.len() + self.later.len();
            self.unread.clear();
            self.later.clear();
            self.events.push_back(HarnessEvent::TurnStopped { unread });
            return;
        }
        if turn.failure.is_none()
            && let Some(next) = self.later.pop_front()
        {
            self.turn.usage = turn.usage;
            if let Err(e) = self.perform(next).await {
                self.events.push_back(HarnessEvent::Error {
                    message: e.to_string(),
                });
            }
            // What follows a message joins its run; what follows `compact` waits for it.
            while self.turn.compacting.is_none()
                && matches!(self.later.front(), Some(Action::Say(_)))
                && let Some(next) = self.later.pop_front()
            {
                let _ = self.perform(next).await;
            }
            return;
        }
        self.later.clear();
        self.events.push_back(match turn.failure {
            None => HarnessEvent::TurnCompleted { usage: turn.usage },
            Some(text) if failures::is_quota(&text) => {
                HarnessEvent::QuotaExhausted { resets_at: None }
            }
            Some(text) if failures::is_sign_in(&text) => HarnessEvent::SignedOut { message: text },
            Some(text) => HarnessEvent::Error { message: text },
        });
    }
}
