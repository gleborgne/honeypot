//! The [`HarnessSession`] an ACP session offers to its callers.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use super::AcpSession;
use crate::{HarnessError, HarnessEvent, HarnessSession, MidTurn, PermissionDecision, UserMessage};

/// Grace period between closing the agent's input and killing its process tree.
const STOP_GRACE: Duration = Duration::from_millis(300);

#[async_trait::async_trait]
impl HarnessSession for AcpSession {
    fn session_id(&self) -> Option<&str> {
        (!self.session_id.is_empty()).then_some(self.session_id.as_str())
    }

    fn mid_turn(&self) -> MidTurn {
        MidTurn::Queue
    }

    fn accepts_images(&self) -> bool {
        self.images
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        if self.closed {
            return Err(HarnessError::Closed);
        }
        if !message.images.is_empty() && !self.images {
            return Err(HarnessError::Unsupported(
                "images: the agent does not declare promptCapabilities.image".into(),
            ));
        }
        if self.turn.is_some() {
            self.queued.push_back(message);
            Ok(())
        } else {
            self.start_prompt(message).await
        }
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if self.closed || !self.permissions.is_empty() {
                return None;
            }
            if self.turn.is_none() {
                // Idle: only surface what already arrived (e.g. process exit).
                match self.rx.try_recv() {
                    Ok(msg) => self.handle_incoming(msg, false).await,
                    Err(mpsc::error::TryRecvError::Empty) => return None,
                    Err(mpsc::error::TryRecvError::Disconnected) => self.on_closed().await,
                }
                continue;
            }
            match self.rx.recv().await {
                Some(msg) => self.handle_incoming(msg, false).await,
                None => self.on_closed().await,
            }
        }
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        let pending = self
            .permissions
            .remove(request_id)
            .ok_or_else(|| HarnessError::UnknownPermission(request_id.to_owned()))?;
        let kinds: [&str; 2] = match decision {
            PermissionDecision::Allow => ["allow_once", "allow_always"],
            PermissionDecision::Deny => ["reject_once", "reject_always"],
        };
        let option_id = kinds.iter().find_map(|kind| {
            pending
                .options
                .iter()
                .find(|o| o.get("kind").and_then(Value::as_str) == Some(kind))
                .and_then(|o| o.get("optionId"))
                .cloned()
        });
        let outcome = match option_id {
            Some(id) => json!({"outcome": "selected", "optionId": id}),
            None => json!({"outcome": "cancelled"}),
        };
        self.write(&json!({
            "jsonrpc": "2.0", "id": pending.rpc_id, "result": {"outcome": outcome}
        }))
        .await
    }

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        if self.closed || self.turn.is_none() || self.interrupting {
            return Ok(());
        }
        self.interrupting = true;
        self.write(&json!({
            "jsonrpc": "2.0", "method": "session/cancel",
            "params": {"sessionId": self.session_id}
        }))
        .await?;
        // A client that cancels must answer the pending requests as cancelled (ACP, "Prompt
        // turn").
        for (_, pending) in std::mem::take(&mut self.permissions) {
            self.write(&json!({
                "jsonrpc": "2.0", "id": pending.rpc_id,
                "result": {"outcome": {"outcome": "cancelled"}}
            }))
            .await?;
        }
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        if !self.closed {
            let cancel = json!({
                "jsonrpc": "2.0", "method": "session/cancel",
                "params": {"sessionId": self.session_id}
            });
            let _ = self.write(&cancel).await;
            let _ = self.writer.shutdown().await;
            if let Some(child) = &mut self.child {
                // Short grace period for a clean exit, then kill what is left of the tree
                // (subprocesses may outlive the agent).
                if !self.options.kill_on_stop {
                    let _ = tokio::time::timeout(STOP_GRACE, child.wait()).await;
                }
                child.kill_tree();
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            }
        }
        self.closed = true;
        self.turn = None;
        self.queued.clear();
        self.permissions.clear();
        self.events.clear();
        Ok(())
    }
}
