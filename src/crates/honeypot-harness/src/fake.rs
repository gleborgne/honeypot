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
//! Any [`HarnessEvent`] can be scripted, e.g. the agent's to-do list:
//! `{ type: plan, steps: [{ title: "Read the plan", status: in_progress }] }`
//! (`status` defaults to `pending`).
//!
//! `session_started` is emitted automatically at the start, and `turn_completed` at the end of each turn.
//!
//! A message sent while a turn runs is delivered (the default, like Claude Code): the next
//! turn's events are played inside the running turn, which still ends with one
//! `turn_completed`. `queue_mid_turn: true` makes the session ask callers to hold such
//! messages until the turn ends; `refuse_images: true` makes it reject images. Every message
//! sent is recorded ([`FakeHarness::sent`]), and every start ([`FakeHarness::started`]).
//!
//! `hang: true` on a turn leaves it running after its events until it is interrupted, or a
//! message sent meanwhile plays the next turn. `resumed` gives the turns of the sessions that
//! resume another one (`turns` otherwise). `fixed_settings: true` makes sessions refuse
//! another model or effort while they run, `no_interrupt: true` to stop a turn. With
//! `lost_sessions: true`, no session can be resumed. `commands` lists what is offered after a
//! `/`: `[{ name: review, description: Reviews. }]`.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use honeypot_core::{HarnessKind, LimitReport, SessionControls, SlashCommand};
use serde::{Deserialize, Serialize};

use crate::{
    Harness, HarnessError, HarnessEvent, HarnessSession, LiveSettings, MidTurn, PermissionDecision,
    SessionSpec, TokenUsage, UserMessage,
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FakeScript {
    pub turns: Vec<FakeTurn>,
    /// The session reports [`MidTurn::Queue`] instead of [`MidTurn::Deliver`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_mid_turn: bool,
    /// The session does not accept images.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refuse_images: bool,
    /// The turns of the sessions that resume another one. Absent: `turns`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed: Option<Vec<FakeTurn>>,
    /// The sessions do not take another model or effort while they run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_settings: bool,
    /// The sessions cannot stop a turn: only their process stops.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_interrupt: bool,
    /// Resuming a session fails.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost_sessions: bool,
    /// What the sessions offer after a `/`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<SlashCommand>,
    /// What is left of the subscription. Absent: the harness cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<LimitReport>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FakeTurn {
    pub events: Vec<HarnessEvent>,
    /// The turn does not end by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hang: bool,
    /// Messages of the turn reported as not read when it is interrupted.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unread: usize,
    /// What the turn cost, reported at its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
    /// What the human may answer, told after the end of the turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
fn is_zero(n: &usize) -> bool {
    *n == 0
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
    sent: Arc<Mutex<Vec<UserMessage>>>,
    started: Arc<Mutex<Vec<SessionSpec>>>,
    configured: Arc<Mutex<Vec<LiveSettings>>>,
}

impl FakeHarness {
    pub fn new(script: FakeScript) -> Self {
        Self {
            script,
            sent: Arc::default(),
            started: Arc::default(),
            configured: Arc::default(),
        }
    }

    /// Every session started or resumed, in order.
    pub fn started(&self) -> Vec<SessionSpec> {
        self.started.lock().map(|v| v.clone()).unwrap_or_default()
    }

    /// The settings changed in running sessions, in order.
    pub fn configured(&self) -> Vec<LiveSettings> {
        self.configured
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default()
    }

    /// Every message sent to the sessions of this harness, in order.
    pub fn sent(&self) -> Vec<UserMessage> {
        self.sent.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl Harness for FakeHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Fake
    }

    fn controls(&self) -> SessionControls {
        SessionControls::ALL
    }

    async fn commands(&self, _spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        Ok(self.script.commands.clone())
    }

    async fn limits(&self, _spec: SessionSpec) -> Result<LimitReport, HarnessError> {
        self.script
            .limits
            .clone()
            .ok_or_else(|| HarnessError::Unsupported("give its limits".into()))
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        if let Ok(mut started) = self.started.lock() {
            started.push(spec.clone());
        }
        if self.script.lost_sessions && spec.resume.is_some() {
            return Err(HarnessError::Spawn("no such session".into()));
        }
        let turns = match &self.script.resumed {
            Some(resumed) if spec.resume.is_some() => resumed.clone(),
            _ => self.script.turns.clone(),
        };
        let session_id = spec
            .resume
            .unwrap_or_else(|| format!("fake-{}", std::process::id()));
        let mut pending = VecDeque::new();
        pending.push_back(HarnessEvent::SessionStarted {
            session_id: session_id.clone(),
        });
        Ok(Box::new(FakeSession {
            session_id,
            turns: turns.into(),
            hanging: false,
            unread: 0,
            suggestion: None,
            fixed_settings: self.script.fixed_settings,
            no_interrupt: self.script.no_interrupt,
            configured: Arc::clone(&self.configured),
            pending,
            waiting_permission: None,
            closed: false,
            mid_turn: if self.script.queue_mid_turn {
                MidTurn::Queue
            } else {
                MidTurn::Deliver
            },
            accepts_images: !self.script.refuse_images,
            sent: Arc::clone(&self.sent),
        }))
    }
}

struct FakeSession {
    session_id: String,
    turns: VecDeque<FakeTurn>,
    /// The running turn waits to be interrupted.
    hanging: bool,
    unread: usize,
    suggestion: Option<String>,
    fixed_settings: bool,
    no_interrupt: bool,
    configured: Arc<Mutex<Vec<LiveSettings>>>,
    /// Events of the current turn, not yet emitted.
    pending: VecDeque<HarnessEvent>,
    /// Pending permission request: nothing more is emitted before the answer.
    waiting_permission: Option<String>,
    closed: bool,
    mid_turn: MidTurn,
    accepts_images: bool,
    sent: Arc<Mutex<Vec<UserMessage>>>,
}

#[async_trait]
impl HarnessSession for FakeSession {
    fn session_id(&self) -> Option<&str> {
        Some(&self.session_id)
    }

    fn mid_turn(&self) -> MidTurn {
        self.mid_turn
    }

    fn accepts_images(&self) -> bool {
        self.accepts_images
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        if self.closed {
            return Err(HarnessError::Closed);
        }
        if !message.images.is_empty() && !self.accepts_images {
            return Err(HarnessError::Unsupported("images".into()));
        }
        if let Ok(mut sent) = self.sent.lock() {
            sent.push(message);
        }
        // Mid-turn delivery: the running turn goes on with the next turn's events and still
        // ends with a single `turn_completed`.
        if self.mid_turn == MidTurn::Deliver
            && matches!(
                self.pending.back(),
                Some(HarnessEvent::TurnCompleted { .. })
            )
        {
            self.pending.pop_back();
        }
        match self.turns.pop_front() {
            Some(turn) => {
                self.hanging = turn.hang;
                self.unread = turn.unread;
                self.suggestion = turn.suggestion;
                self.pending.extend(turn.events);
                if !turn.hang {
                    self.pending
                        .push_back(HarnessEvent::TurnCompleted { usage: turn.usage });
                }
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
        if self.pending.is_empty() && self.hanging {
            std::future::pending::<()>().await;
        }
        let event = self.pending.pop_front()?;
        if let HarnessEvent::PermissionRequested { request_id, .. } = &event {
            self.waiting_permission = Some(request_id.clone());
        }
        Some(event)
    }

    async fn reply_suggestion(&mut self) -> Option<String> {
        self.suggestion.take()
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

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        if self.no_interrupt {
            return Err(HarnessError::Unsupported("interrupt".into()));
        }
        // A turn that just ended stays ended.
        let ended = self.waiting_permission.is_none()
            && matches!(
                self.pending.back(),
                Some(HarnessEvent::TurnCompleted { .. })
            )
            && self.pending.len() == 1;
        if !ended && (self.hanging || !self.pending.is_empty()) {
            self.pending.clear();
            self.waiting_permission = None;
            self.hanging = false;
            self.pending.push_back(HarnessEvent::TurnStopped {
                unread: self.unread,
            });
        }
        Ok(())
    }

    async fn configure(&mut self, settings: LiveSettings) -> Result<(), HarnessError> {
        if self.fixed_settings {
            return Err(HarnessError::Unsupported("live settings".into()));
        }
        if let Ok(mut configured) = self.configured.lock() {
            configured.push(settings);
        }
        Ok(())
    }

    fn unread(&self) -> usize {
        self.unread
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
    use crate::{PlanStatus, PlanStep};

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
    async fn a_hanging_turn_ends_when_it_is_interrupted() {
        let script =
            "turns:\n  - { events: [{ type: message, text: a }], hang: true, unread: 1 }\n";
        let harness = FakeHarness::new(FakeScript::from_yaml(script).unwrap());
        let mut session = harness.start(SessionSpec::default()).await.unwrap();
        session.send("go".into()).await.unwrap();
        for _ in 0..2 {
            session.next_event().await.unwrap();
        }
        let wait = std::time::Duration::from_millis(20);
        assert!(
            tokio::time::timeout(wait, session.next_event())
                .await
                .is_err()
        );
        session.interrupt().await.unwrap();
        assert_eq!(
            session.next_event().await,
            Some(HarnessEvent::TurnStopped { unread: 1 })
        );
        assert_eq!(session.next_event().await, None);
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

    const TWO_TURNS: &str = r#"
turns:
  - events:
      - { type: message, text: "first" }
  - events:
      - { type: message, text: "second" }
"#;

    #[tokio::test]
    async fn a_mid_turn_message_extends_the_running_turn() {
        let harness = FakeHarness::new(FakeScript::from_yaml(TWO_TURNS).unwrap());
        let mut session = harness.start(SessionSpec::default()).await.unwrap();
        assert_eq!(session.mid_turn(), MidTurn::Deliver);
        session.send("go".into()).await.unwrap();
        // The turn is running: the started event is out, the rest is pending.
        assert!(matches!(
            session.next_event().await,
            Some(HarnessEvent::SessionStarted { .. })
        ));
        let image = crate::ImageInput {
            media_type: "image/png".into(),
            data: vec![1, 2, 3],
        };
        session
            .send(UserMessage {
                text: "look".into(),
                images: vec![image.clone()],
            })
            .await
            .unwrap();
        let events = drain(&mut session).await;
        assert_eq!(
            events,
            vec![
                HarnessEvent::Message {
                    text: "first".into()
                },
                HarnessEvent::Message {
                    text: "second".into()
                },
                HarnessEvent::TurnCompleted { usage: None },
            ]
        );
        let sent = harness.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].images, vec![image]);
    }

    #[tokio::test]
    async fn queue_mode_and_image_refusal_come_from_the_script() {
        let script =
            FakeScript::from_yaml("turns: []\nqueue_mid_turn: true\nrefuse_images: true\n")
                .unwrap();
        let harness = FakeHarness::new(script);
        let mut session = harness.start(SessionSpec::default()).await.unwrap();
        assert_eq!(session.mid_turn(), MidTurn::Queue);
        assert!(!session.accepts_images());
        let err = session
            .send(UserMessage {
                text: "x".into(),
                images: vec![crate::ImageInput {
                    media_type: "image/png".into(),
                    data: vec![0],
                }],
            })
            .await
            .unwrap_err();
        assert!(matches!(err, HarnessError::Unsupported(_)));
        assert!(harness.sent().is_empty());
    }

    #[tokio::test]
    async fn a_script_can_emit_a_plan() {
        let script = FakeScript::from_yaml(
            r#"
turns:
  - events:
      - type: plan
        steps:
          - { title: "Read", status: completed }
          - { title: "Write", status: in_progress }
          - { title: "Test" }
"#,
        )
        .unwrap();
        let mut session = FakeHarness::new(script)
            .start(SessionSpec::default())
            .await
            .unwrap();
        session.send("go".into()).await.unwrap();
        let step = |title: &str, status| PlanStep {
            result: None,
            title: title.into(),
            status,
        };
        assert_eq!(
            drain(&mut session).await[1],
            HarnessEvent::Plan {
                steps: vec![
                    step("Read", PlanStatus::Completed),
                    step("Write", PlanStatus::InProgress),
                    step("Test", PlanStatus::Pending),
                ]
            }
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
