use jiff::Timestamp;
use serde_json::{Value, json};

use crate::event::{EventEnvelope, EventPayload, ExecutionEvent};
use crate::{AgentRole, AgentRunStatus, ExecutionStatus, HarnessKind, Progress, StepState};

/// Wraps events in envelopes with seq 1, 2, 3… and deterministic timestamps.
pub fn envelopes<E: EventPayload>(events: Vec<E>) -> Vec<EventEnvelope<E>> {
    events
        .into_iter()
        .zip(1u64..)
        .map(|(event, seq)| EventEnvelope {
            v: E::SCHEMA_VERSION,
            seq,
            ts: Timestamp::from_second(1_800_000_000 + seq as i64).unwrap(),
            event,
        })
        .collect()
}

/// Writes the journal of a run whose agents work in the step `build`.
#[derive(Default)]
pub struct Agents {
    pub events: Vec<ExecutionEvent>,
    calls: u32,
}

/// The journal of a run that runs, as `script` tells it.
pub fn agent_journal(script: impl FnOnce(&mut Agents)) -> Vec<EventEnvelope<ExecutionEvent>> {
    let mut agents = Agents::default();
    agents.events.push(ExecutionEvent::StatusChanged {
        status: ExecutionStatus::Running,
        reason: None,
    });
    agents.events.push(ExecutionEvent::StepStateChanged {
        step: "build".into(),
        state: StepState::Running,
        reason: None,
    });
    script(&mut agents);
    envelopes(agents.events)
}

impl Agents {
    /// The checks of the project, by name.
    pub fn declare(&mut self, checks: Value) {
        self.events.push(ExecutionEvent::Started {
            task: "t".into(),
            resolved_config: json!({ "project": { "repos": [{ "checks": checks }] } }),
        });
    }

    /// Registers an agent and puts it to work.
    pub fn agent(&mut self, agent: &str, parent: Option<&str>) {
        self.events.push(ExecutionEvent::AgentRegistered {
            step: "build".into(),
            agent: agent.into(),
            name: "dev".into(),
            role: AgentRole::StepAgent,
            repo: None,
            parent: parent.map(str::to_owned),
            label: None,
            worktree: None,
            key: None,
            prompt: None,
            optional: false,
            early_result: false,
            worker: false,
            runs_on: Default::default(),
        });
        self.status(agent, AgentRunStatus::Running);
    }

    pub fn status(&mut self, agent: &str, status: AgentRunStatus) {
        self.events.push(ExecutionEvent::AgentStatusChanged {
            step: "build".into(),
            agent: agent.into(),
            status,
        });
    }

    pub fn session(&mut self, agent: &str, harness: HarnessKind) {
        self.events.push(ExecutionEvent::AgentSessionStarted {
            step: "build".into(),
            agent: agent.into(),
            name: "dev".into(),
            harness,
            model: None,
            account: None,
            handover: false,
        });
    }

    pub fn call(&mut self, agent: &str, id: &str, tool: &str, input: Value) {
        self.events.push(ExecutionEvent::ToolCall {
            step: "build".into(),
            agent: agent.into(),
            tool: tool.into(),
            input,
            call_id: Some(id.into()),
        });
    }

    pub fn result(&mut self, agent: &str, id: &str, output: Value, is_error: bool) {
        self.events.push(ExecutionEvent::ToolResult {
            step: "build".into(),
            agent: agent.into(),
            call_id: id.into(),
            output,
            is_error,
            attachments: Vec::new(),
        });
    }

    fn next_call(&mut self) -> String {
        self.calls += 1;
        format!("call-{}", self.calls)
    }

    /// A command, from its call to its result.
    pub fn shell(&mut self, agent: &str, command: &str, output: &str, is_error: bool) {
        let id = self.next_call();
        self.call(agent, &id, "Bash", json!({ "command": command }));
        self.result(agent, &id, json!(output), is_error);
    }

    /// A file written for sure.
    pub fn write(&mut self, agent: &str, path: &str) {
        let id = self.next_call();
        self.call(agent, &id, "Edit", json!({ "file_path": path }));
        self.result(agent, &id, json!("ok"), false);
    }

    pub fn says(&mut self, agent: &str, text: &str) {
        self.events.push(ExecutionEvent::AgentMessage {
            step: "build".into(),
            agent: agent.into(),
            text: text.into(),
        });
    }

    pub fn progress(&mut self, agent: &str, progress: Progress) {
        self.events.push(ExecutionEvent::AgentProgress {
            step: "build".into(),
            agent: agent.into(),
            progress,
            label: None,
        });
    }

    pub fn compacted(&mut self, agent: &str) {
        self.events.push(ExecutionEvent::ConversationCompacted {
            step: "build".into(),
            agent: agent.into(),
            tokens_before: None,
            tokens_after: None,
        });
    }

    pub fn turn_over(&mut self, agent: &str) {
        self.events.push(ExecutionEvent::AgentTurnStopped {
            step: "build".into(),
            agent: agent.into(),
            waiting: Vec::new(),
        });
    }
}
