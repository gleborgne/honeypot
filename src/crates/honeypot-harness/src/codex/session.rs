//! The state of a conversation with `codex app-server`, and what it offers to its callers.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use honeypot_process::SupervisedChild;
use serde_json::{Value, json};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::access::Access;
use super::approvals::{Answer, Approval};
use super::incoming::{Limits, Typing, Usage};
use super::no_tools::NoTools;
use super::turns::{Sent, Started, Turn};
use crate::json_rpc::{self, Incoming};
use crate::{
    HarnessError, HarnessEvent, HarnessSession, LiveSettings, MidTurn, PermissionDecision,
    UserMessage,
};

/// Time given to Codex to save the conversation once its input is closed.
pub(super) const STOP_GRACE: Duration = Duration::from_secs(1);

/// Kept across cancelled `next_event` calls while a thread is being resumed.
pub(super) type Resuming = Pin<Box<dyn Future<Output = Result<CodexSession, HarnessError>> + Send>>;

/// A `codex app-server` process with its conversation.
pub(super) struct CodexSession {
    /// Closed (dropped) to end the process.
    pub(super) writer: Option<ChildStdin>,
    pub(super) rx: mpsc::UnboundedReceiver<Incoming>,
    pub(super) reader_task: JoinHandle<()>,
    pub(super) child: Option<SupervisedChild>,
    pub(super) resuming: Option<Resuming>,
    pub(super) workdir: PathBuf,
    /// Set when the session must have no built-in tool.
    pub(super) no_tools: Option<NoTools>,
    pub(super) access: Option<Access>,
    /// Empty until the conversation is open.
    pub(super) thread_id: String,
    pub(super) next_id: u64,
    pub(super) events: VecDeque<HarnessEvent>,
    pub(super) turn: Turn,
    /// The last turn that ended: what still comes about it is old news.
    pub(super) over: Option<String>,
    /// The messages Codex has not read, oldest first.
    pub(super) unread: VecDeque<Sent>,
    /// The request that starts the turn, and the messages it carries.
    pub(super) asked: Option<Started>,
    /// Goes with the next turn, and stays for the following ones.
    pub(super) settings: LiveSettings,
    /// The human stops the running turn.
    pub(super) interrupting: bool,
    pub(super) approvals: HashMap<String, Approval>,
    /// The files of each patch, by item: its approval request does not repeat them.
    pub(super) changes: HashMap<String, Vec<Value>>,
    /// The items whose calls were emitted and have no result yet.
    pub(super) open_items: HashSet<String>,
    pub(super) typing: Typing,
    /// The one of them whose text is told as it comes.
    pub(super) shown: String,
    pub(super) usage: Usage,
    pub(super) limits: Limits,
    pub(super) closed: bool,
}

impl Drop for CodexSession {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

impl CodexSession {
    pub(super) async fn write(&mut self, message: &Value) -> Result<(), HarnessError> {
        let writer = self.writer.as_mut().ok_or(HarnessError::Closed)?;
        json_rpc::write_message(writer, message).await
    }

    /// Sends a request without waiting for its answer. Returns its id.
    pub(super) async fn ask(&mut self, method: &str, params: Value) -> Result<u64, HarnessError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"id": id, "method": method, "params": params}))
            .await?;
        Ok(id)
    }

    /// Asks the next question of `approval`.
    pub(super) fn ask_permission(&mut self, mut approval: Approval) {
        let Some((tool, input)) = approval.questions.pop_front() else {
            return;
        };
        let request_id = format!("codex-{}", uuid::Uuid::new_v4());
        self.approvals.insert(request_id.clone(), approval);
        self.events.push_back(HarnessEvent::PermissionRequested {
            request_id,
            tool,
            input,
        });
    }

    /// A built-in tool shows up where there must be none: the process ends now.
    pub(super) async fn end_for_tool(&mut self, tool: &str) {
        self.writer = None;
        if let Some(child) = &mut self.child {
            json_rpc::end(child, None).await;
        }
        self.closed = true;
        self.turn = Turn::Idle;
        self.unread.clear();
        self.approvals.clear();
        self.events.push_back(HarnessEvent::Error {
            message: format!(
                "codex used a tool this session must not have ({tool}): session ended"
            ),
        });
    }

    pub(super) async fn reply(&mut self, id: &Value, result: Value) -> Result<(), HarnessError> {
        self.write(&json!({"id": id, "result": result})).await
    }
}

#[async_trait::async_trait]
impl HarnessSession for CodexSession {
    fn session_id(&self) -> Option<&str> {
        (!self.thread_id.is_empty()).then_some(self.thread_id.as_str())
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
        if self.resuming.is_some() {
            self.resume_for_access().await?;
        }
        let action = self.action(message).await?;
        self.submit(action).await
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if self.closed || !self.approvals.is_empty() {
                return None;
            }
            if self.resuming.is_some() {
                if self.unread.is_empty() {
                    return None;
                }
                if let Err(error) = self.start_turn().await {
                    return Some(HarnessEvent::Error {
                        message: error.to_string(),
                    });
                }
                continue;
            }
            let message = if self.turn == Turn::Idle {
                // Only surface what already arrived (e.g. process exit).
                match self.rx.try_recv() {
                    Ok(message) => message,
                    Err(mpsc::error::TryRecvError::Empty) => return None,
                    Err(mpsc::error::TryRecvError::Disconnected) => Incoming::Closed,
                }
            } else {
                self.rx.recv().await.unwrap_or(Incoming::Closed)
            };
            self.handle(message).await;
        }
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        let approval = self
            .approvals
            .remove(request_id)
            .ok_or_else(|| HarnessError::UnknownPermission(request_id.to_owned()))?;
        let answer = match decision {
            PermissionDecision::Allow if !approval.questions.is_empty() => {
                self.ask_permission(approval);
                return Ok(());
            }
            PermissionDecision::Allow => Answer::Allow,
            PermissionDecision::Deny => Answer::Deny,
        };
        self.reply(&approval.rpc_id, approval.write(answer)).await
    }

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        if self.resuming.is_some() && !self.unread.is_empty() {
            let unread = std::mem::take(&mut self.unread).len();
            self.usage.end_turn();
            self.events.push_back(HarnessEvent::TurnStopped { unread });
            return Ok(());
        }
        if self.closed || self.turn == Turn::Idle || self.interrupting {
            return Ok(());
        }
        self.interrupting = true;
        // Without the id of the turn, `turn_runs` does it as soon as it comes.
        self.interrupt_turn().await?;
        for (_, approval) in std::mem::take(&mut self.approvals) {
            self.reply(&approval.rpc_id, approval.write(Answer::Cancel))
                .await?;
        }
        Ok(())
    }

    async fn configure(&mut self, settings: LiveSettings) -> Result<(), HarnessError> {
        if let Some(access) = &mut self.access {
            access.remember_settings(&settings);
        }
        self.settings.model = settings.model.or(self.settings.model.take());
        self.settings.effort = settings.effort.or(self.settings.effort.take());
        Ok(())
    }

    fn set_codex_full_access(&mut self, full: bool) {
        if let Some(access) = &mut self.access {
            access.want(full);
        }
    }

    fn unread(&self) -> usize {
        self.unread.len()
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        self.resuming = None;
        if self.writer.take().is_some()
            && let Some(child) = &mut self.child
        {
            json_rpc::end(child, Some(STOP_GRACE)).await;
        }
        self.closed = true;
        self.turn = Turn::Idle;
        self.unread.clear();
        self.approvals.clear();
        self.events.clear();
        Ok(())
    }
}
