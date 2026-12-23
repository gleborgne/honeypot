//! The state of a session of `pi --mode rpc`, and what it offers to its callers.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use honeypot_process::SupervisedChild;
use serde_json::{Value, json};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::commands::action;
use super::turns::{Action, Turn, Unread};
use crate::{
    HarnessError, HarnessEvent, HarnessSession, LiveSettings, MidTurn, PermissionDecision,
    UserMessage, json_rpc,
};

/// Time given to Pi to save the session once its input is closed.
const STOP_GRACE: Duration = Duration::from_secs(1);

/// Longest wait for the answer to a command that needs no model.
const ANSWER: Duration = Duration::from_secs(30);

/// A `pi --mode rpc` process.
pub(super) struct PiSession {
    /// Closed (dropped) to end the process.
    writer: Option<ChildStdin>,
    /// Ends when Pi does.
    pub(super) rx: mpsc::UnboundedReceiver<Value>,
    reader_task: JoinHandle<()>,
    pub(super) child: SupervisedChild,
    pub(super) session_id: String,
    next_id: u64,
    pub(super) events: VecDeque<HarnessEvent>,
    pub(super) turn: Turn,
    /// The messages Pi has not read, oldest first.
    pub(super) unread: VecDeque<Unread>,
    /// What waits for a compaction, or for the end of the run before one.
    pub(super) later: VecDeque<Action>,
    /// The dialogs of our extension that wait for the human.
    pub(super) permissions: HashSet<String>,
    /// The text of the message being typed.
    pub(super) typed: String,
    /// What the context of the model can hold.
    pub(super) window: Option<u64>,
    /// Choosing a model puts back its own effort.
    pub(super) effort: Option<String>,
    pub(super) closed: bool,
}

impl Drop for PiSession {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

impl PiSession {
    pub(super) fn new(
        stdout: ChildStdout,
        stdin: ChildStdin,
        child: SupervisedChild,
        session_id: String,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let decode = |line: &[u8]| serde_json::from_slice(line).ok();
        Self {
            writer: Some(stdin),
            rx,
            reader_task: tokio::spawn(json_rpc::read_lines(stdout, tx, decode)),
            child,
            session_id,
            next_id: 1,
            events: VecDeque::new(),
            turn: Turn::default(),
            unread: VecDeque::new(),
            later: VecDeque::new(),
            permissions: HashSet::new(),
            typed: String::new(),
            window: None,
            effort: None,
            closed: false,
        }
    }

    async fn write(&mut self, message: &Value) -> Result<(), HarnessError> {
        let writer = self.writer.as_mut().ok_or(HarnessError::Closed)?;
        json_rpc::write_message(writer, message).await
    }

    /// Sends a command without waiting for its answer. Returns its id.
    pub(super) async fn command(&mut self, mut command: Value) -> Result<String, HarnessError> {
        let id = format!("honeypot-{}", self.next_id);
        self.next_id += 1;
        command["id"] = json!(id);
        self.write(&command).await?;
        Ok(id)
    }

    /// Sends a command and waits for its answer. What comes meanwhile is handled.
    pub(super) async fn request(&mut self, command: Value) -> Result<Value, HarnessError> {
        let name = command["type"].as_str().unwrap_or_default().to_owned();
        let id = self.command(command).await?;
        let answer = async {
            loop {
                let Some(mut message) = self.rx.recv().await else {
                    self.on_closed().await;
                    return Err(HarnessError::Closed);
                };
                if message["type"] != "response" || message["id"] != id.as_str() {
                    self.handle(message).await;
                } else if message["success"] == false {
                    let error = message["error"].as_str().unwrap_or("no reason given");
                    return Err(HarnessError::Unsupported(format!("{name}: {error}")));
                } else {
                    return Ok(message["data"].take());
                }
            }
        };
        tokio::time::timeout(ANSWER, answer)
            .await
            .unwrap_or_else(|_| Err(HarnessError::Spawn("pi does not answer".into())))
    }

    /// Answers a dialog. A write error means Pi is gone: the reader reports it.
    pub(super) async fn reply(&mut self, id: &str, mut answer: Value) {
        answer["type"] = json!("extension_ui_response");
        answer["id"] = json!(id);
        let _ = self.write(&answer).await;
    }

    async fn apply(&mut self, settings: &LiveSettings) -> Result<(), HarnessError> {
        if let Some(model) = &settings.model {
            self.set_model(model).await?;
        }
        let effort = settings.effort.clone().or_else(|| self.effort.clone());
        match effort {
            Some(effort) => self.set_effort(&effort).await,
            None => Ok(()),
        }
    }
}

#[async_trait::async_trait]
impl HarnessSession for PiSession {
    fn session_id(&self) -> Option<&str> {
        Some(&self.session_id)
    }

    fn mid_turn(&self) -> MidTurn {
        MidTurn::Deliver
    }

    fn accepts_images(&self) -> bool {
        true
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        if self.closed {
            return Err(HarnessError::Closed);
        }
        self.submit(action(message)).await
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if self.closed || !self.permissions.is_empty() {
                return None;
            }
            let message = if self.is_busy() || self.turn.interrupting {
                self.rx.recv().await
            } else {
                // Only surface what already arrived (e.g. process exit).
                match self.rx.try_recv() {
                    Ok(message) => Some(message),
                    Err(mpsc::error::TryRecvError::Empty) => return None,
                    Err(mpsc::error::TryRecvError::Disconnected) => None,
                }
            };
            match message {
                Some(message) => self.handle(message).await,
                None => self.on_closed().await,
            }
        }
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        if !self.permissions.remove(request_id) {
            return Err(HarnessError::UnknownPermission(request_id.to_owned()));
        }
        let allowed = decision == PermissionDecision::Allow;
        self.reply(request_id, json!({"confirmed": allowed})).await;
        Ok(())
    }

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        if self.closed || !self.is_busy() || self.turn.interrupting {
            return Ok(());
        }
        self.turn.interrupting = true;
        self.halt().await;
        for id in std::mem::take(&mut self.permissions) {
            self.reply(&id, json!({"cancelled": true})).await;
        }
        self.settle().await;
        Ok(())
    }

    async fn configure(&mut self, settings: LiveSettings) -> Result<(), HarnessError> {
        match self.apply(&settings).await {
            Err(HarnessError::Unsupported(message)) => {
                self.events
                    .push_back(HarnessEvent::SettingsRefused { message });
                Ok(())
            }
            other => other,
        }
    }

    fn unread(&self) -> usize {
        self.unread.len() + self.later.len()
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        if self.writer.take().is_some() {
            json_rpc::end(&mut self.child, Some(STOP_GRACE)).await;
        }
        self.closed = true;
        self.turn = Turn::default();
        self.unread.clear();
        self.later.clear();
        self.permissions.clear();
        self.events.clear();
        Ok(())
    }
}
