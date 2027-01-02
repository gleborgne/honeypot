//! The order of things in a run, for the performance traces: who starts, sleeps, waits, ends.

use honeypot_core::{Actor, ExecutionEvent, HumanRequestKind};
use honeypot_trace::{Line, What};

use super::ExecutionCtx;

impl ExecutionCtx {
    /// Most events say nothing here: the cost of a turn has its own line.
    /// The lines come once the event is in the journal.
    pub(super) fn trace_event(&self, event: &ExecutionEvent) {
        let (agent, what) = match event {
            ExecutionEvent::StatusChanged { status, .. } => (None, What::Run { status: *status }),
            ExecutionEvent::StepStateChanged { step, state, .. } => (
                None,
                What::Step {
                    step: step.to_string(),
                    state: *state,
                },
            ),
            ExecutionEvent::AgentRegistered {
                agent,
                name,
                parent,
                worker,
                ..
            } => (
                Some(agent),
                What::Created {
                    profile: name.clone(),
                    parent: parent.clone(),
                    worker: *worker,
                },
            ),
            ExecutionEvent::AgentStatusChanged { agent, status, .. } => {
                (Some(agent), What::Status { status: *status })
            }
            ExecutionEvent::PermissionRequested { request, agent, .. } => (
                Some(agent),
                What::Asked {
                    request: request.to_string(),
                    kind: "permission".to_owned(),
                },
            ),
            ExecutionEvent::HumanRequested {
                request,
                kind,
                agent,
                ..
            } => (
                agent.as_ref(),
                What::Asked {
                    request: request.to_string(),
                    kind: kind_name(*kind).to_owned(),
                },
            ),
            ExecutionEvent::HumanAnswered { request, by, .. } => (
                None,
                What::Answered {
                    request: request.to_string(),
                    withdrawn: false,
                    concierge: *by == Actor::Concierge,
                },
            ),
            ExecutionEvent::PermissionAnswered { request, .. } => (
                None,
                What::Answered {
                    request: request.to_string(),
                    withdrawn: false,
                    concierge: false,
                },
            ),
            ExecutionEvent::RequestsWithdrawn { requests, .. } => {
                for request in requests {
                    self.trace_line(
                        None,
                        What::Answered {
                            request: request.to_string(),
                            withdrawn: true,
                            concierge: false,
                        },
                    );
                }
                return;
            }
            _ => return,
        };
        self.trace_line(agent, what);
    }

    fn trace_line(&self, agent: Option<&String>, what: What) {
        self.services.tracer.write(|| {
            let mut line = Line::now(what)
                .task(self.task.id.as_str())
                .run(self.id.as_str());
            line.agent = agent.cloned();
            line
        });
    }
}

fn kind_name(kind: HumanRequestKind) -> &'static str {
    match kind {
        HumanRequestKind::Review => "review",
        HumanRequestKind::Question => "question",
        HumanRequestKind::AskHuman => "ask_human",
        HumanRequestKind::AskParent => "ask_parent",
        HumanRequestKind::LoopMax => "loop_max",
        HumanRequestKind::StepFailure => "step_failure",
    }
}
