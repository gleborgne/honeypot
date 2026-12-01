//! Fake harness (spec §6, "Fake harness").
//!
//! It replays a scenario: a list of turns. Each message sent triggers the next turn.
//! A permission request blocks the turn until it is answered.
//!
//! ```yaml
//! turns:
//!   - events:
//!       - { type: message, text: "I am reading the plan." }
//!       - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
//!       - { type: message, text: "Tests OK." }
//! ```
//! `session_started` is emitted automatically at the start, and `turn_completed` at the end of each turn.

use std::collections::VecDeque;
use std::path::Path;

use async_trait::async_trait;
use honeypot_core::HarnessKind;
use serde::{Deserialize, Serialize};

use crate::{Harness, HarnessError, HarnessEvent, HarnessSession, PermissionDecision, SessionSpec};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FakeScript {
    pub turns: Vec<FakeTurn>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FakeTurn {
    pub events: Vec<HarnessEvent>,
}

impl FakeScript {
    pub fn from_yaml(text: &str) -> Result<Self, HarnessError> {
        serde_yaml_ng::from_str(text).map_err(|e| HarnessError::Script(e.to_string()))
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, HarnessError> {
        Self::from_yaml(&std::fs::read_to_string(path)?)
    }
}

/// Harness that always replays the same scenario.
#[derive(Debug, Clone)]
pub struct FakeHarness {
    script: FakeScript,
}

impl FakeHarness {
    pub fn new(script: FakeScript) -> Self {
        Self { script }
    }
}

#[async_trait]
impl Harness for FakeHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let session_id = spec
            .resume
            .unwrap_or_else(|| format!("fake-{}", std::process::id()));
        let mut pending = VecDeque::new();
        pending.push_back(HarnessEvent::SessionStarted {
            session_id: session_id.clone(),
        });
        Ok(Box::new(FakeSession {
            session_id,
            turns: self.script.turns.clone().into(),
            pending,
            waiting_permission: None,
            closed: false,
        }))
    }
}

struct FakeSession {
    session_id: String,
    turns: VecDeque<FakeTurn>,
    /// Events of the current turn, not yet emitted.
    pending: VecDeque<HarnessEvent>,
    /// Pending permission request: nothing more is emitted before the answer.
    waiting_permission: Option<String>,
    closed: bool,
}

#[async_trait]
impl HarnessSession for FakeSession {
    fn session_id(&self) -> Option<&str> {
        Some(&self.session_id)
    }

    async fn send(&mut self, _text: String) -> Result<(), HarnessError> {
        if self.closed {
            return Err(HarnessError::Closed);
        }
        match self.turns.pop_front() {
            Some(turn) => {
                self.pending.extend(turn.events);
                self.pending
                    .push_back(HarnessEvent::TurnCompleted { usage: None });
            }
            None => self.pending.push_back(HarnessEvent::Error {
                message: "scenario finished: no turns left".into(),
            }),
        }
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        if self.closed || self.waiting_permission.is_some() {
            return None;
        }
        let event = self.pending.pop_front()?;
        if let HarnessEvent::PermissionRequested { request_id, .. } = &event {
            self.waiting_permission = Some(request_id.clone());
        }
        Some(event)
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        if self.waiting_permission.as_deref() != Some(request_id) {
            return Err(HarnessError::UnknownPermission(request_id.to_owned()));
        }
        self.waiting_permission = None;
        if decision == PermissionDecision::Deny {
            self.pending.push_front(HarnessEvent::Message {
                text: format!("Permission {request_id} denied."),
            });
        }
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        self.closed = true;
        self.pending.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"
turns:
  - events:
      - { type: message, text: "I am reading the plan." }
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Tests OK." }
"#;

    async fn drain(session: &mut Box<dyn HarnessSession>) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        while let Some(e) = session.next_event().await {
            out.push(e);
        }
        out
    }

    #[tokio::test]
    async fn replays_a_turn_and_blocks_on_permission() {
        let harness = FakeHarness::new(FakeScript::from_yaml(SCRIPT).unwrap());
        let mut session = harness.start(SessionSpec::default()).await.unwrap();

        session.send("Implement the plan".into()).await.unwrap();
        let first = drain(&mut session).await;
        assert!(matches!(first[0], HarnessEvent::SessionStarted { .. }));
        assert!(matches!(
            first.last(),
            Some(HarnessEvent::PermissionRequested { .. })
        ));

        session
            .answer_permission("p1", PermissionDecision::Allow)
            .await
            .unwrap();
        let rest = drain(&mut session).await;
        assert_eq!(
            rest,
            vec![
                HarnessEvent::Message {
                    text: "Tests OK.".into()
                },
                HarnessEvent::TurnCompleted { usage: None },
            ]
        );
    }

    #[tokio::test]
    async fn wrong_permission_id_is_rejected() {
        let harness = FakeHarness::new(FakeScript::from_yaml(SCRIPT).unwrap());
        let mut session = harness.start(SessionSpec::default()).await.unwrap();
        let err = session
            .answer_permission("unknown", PermissionDecision::Allow)
            .await
            .unwrap_err();
        assert!(matches!(err, HarnessError::UnknownPermission(_)));
    }
}
