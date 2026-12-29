//! Settings for a single execution.
use super::{Effort, PermissionPolicy, ResolvedOrchestration, ResolvedStep, single_agent};
use honeypot_core::HarnessKind;

impl ResolvedOrchestration {
    /// Model, effort and optional permissions for the agent of an `agent:<name>` launch, chosen for this run
    /// only. Absent permissions keep the resolved policy. `false`: a recipe or unsupported harness change.
    pub fn set_single_agent_engine(
        &mut self,
        harness: Option<HarnessKind>,
        model: Option<String>,
        effort: Option<Effort>,
        permissions: Option<PermissionPolicy>,
    ) -> bool {
        if single_agent(&self.root.name).is_none() {
            return false;
        }
        for step in &mut self.root.steps {
            if let ResolvedStep::Agent(step) = step {
                if let Some(kind) = harness
                    && kind != step.agent.harness
                {
                    // ACP needs its own command. Fake is only for configured test agents.
                    if matches!(kind, HarnessKind::Acp | HarnessKind::Fake) {
                        return false;
                    }
                    step.agent.harness = kind;
                    step.agent.command = None;
                }
                step.agent.model.clone_from(&model);
                step.agent.effort.clone_from(&effort);
                // A quota fallback must respect the same choice for this run.
                if let Some(policy) = &permissions {
                    let mut agent = &mut step.agent;
                    loop {
                        agent.permissions.clone_from(policy);
                        let Some(next) = agent.fallback.as_mut() else {
                            break;
                        };
                        agent = next;
                    }
                }
            }
        }
        self.hash = self.compute_hash();
        true
    }
}
