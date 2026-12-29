//! The agents of the steps of a run, as its frozen configuration names them.

use std::collections::BTreeMap;

use honeypot_config::ResolvedOrchestration;
use honeypot_config::resolve::{ResolvedAgent, ResolvedStep};
use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct StepAgentView {
    name: String,
    harness: String,
    model: Option<String>,
    /// `step`, `supervisor` or `sub_agent` (one the supervisor may call).
    role: &'static str,
}

fn agent_view(agent: &ResolvedAgent, role: &'static str) -> StepAgentView {
    StepAgentView {
        name: agent.name.clone(),
        harness: agent.harness.to_string(),
        model: agent.model.clone(),
        role,
    }
}

/// The agents of every step of a frozen configuration, by journal step id.
pub(crate) fn step_agents(config: &serde_json::Value) -> BTreeMap<String, Vec<StepAgentView>> {
    fn walk(prefix: &str, steps: &[ResolvedStep], out: &mut BTreeMap<String, Vec<StepAgentView>>) {
        for step in steps {
            let id = format!("{prefix}{}", step.id());
            match step {
                ResolvedStep::Agent(s) => {
                    out.insert(id, vec![agent_view(&s.agent, "step")]);
                }
                ResolvedStep::Supervised(s) => {
                    let mut agents = vec![agent_view(&s.supervisor, "supervisor")];
                    agents.extend(s.allowed_agents.iter().map(|a| agent_view(a, "sub_agent")));
                    out.insert(id, agents);
                }
                ResolvedStep::Loop(s) => walk(prefix, &s.steps, out),
                ResolvedStep::Orchestration(s) => walk(&format!("{id}."), &s.scope.steps, out),
                ResolvedStep::HumanGate(_) | ResolvedStep::Action(_) => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    if let Ok(resolved) = <ResolvedOrchestration as serde::Deserialize>::deserialize(config) {
        walk("", &resolved.root.steps, &mut out);
    }
    out
}
