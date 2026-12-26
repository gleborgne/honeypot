//! What the agents of a tree may create, and the rights a child cannot exceed.

use std::collections::BTreeSet;

use honeypot_config::model::ToolSelection;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::HarnessKind;

use super::MAX_DEPTH;

/// What the agents of one tree may create, decided by the step at its root.
#[derive(Debug, Default)]
pub(crate) struct Crew {
    pub allowed: Vec<ResolvedAgent>,
    /// The human chose `allowed` in the recipe: the agents of a supervisor keep their own
    /// permissions (a read-only lead still runs developers that write).
    pub recipe: bool,
    /// The agents below the supervisor come from a plan, with what the human chose for each
    /// one: when one fails, the human decides (see `planned`).
    pub planned: bool,
    /// Agents of the tree working at once, the root not counted.
    pub max_agents: Option<u32>,
}

impl Crew {
    /// The crew, for an agent `depth` levels below the first one of the step, if it may still
    /// create agents.
    pub fn open_at(&self, depth: u32) -> Option<&Self> {
        (!self.allowed.is_empty() && depth < MAX_DEPTH).then_some(self)
    }
}

/// The part of a parent's profile its children cannot exceed (with the permission policy,
/// see [`ExecutionCtx::policy_verdict`]).
#[derive(Debug, Clone)]
pub(crate) struct Grant {
    pub harness: HarnessKind,
    pub tools: ToolSelection,
    pub user_settings: bool,
}

impl Grant {
    pub fn of(agent: &ResolvedAgent) -> Self {
        Self {
            harness: agent.harness,
            tools: agent.tools.clone(),
            user_settings: agent.user_settings,
        }
    }

    /// Narrows a child and its fallbacks. Tool names belong to a harness: the selection
    /// only applies to the same one.
    pub fn restrict(&self, child: &mut ResolvedAgent) {
        let mut next = Some(child);
        while let Some(agent) = next {
            agent.user_settings &= self.user_settings;
            if agent.harness == self.harness {
                if let Some(parent) = &self.tools.allow {
                    let kept = match agent.tools.allow.take() {
                        Some(own) => own.into_iter().filter(|t| parent.contains(t)).collect(),
                        None => parent.clone(),
                    };
                    agent.tools.allow = Some(kept);
                }
                let denied: BTreeSet<String> = agent
                    .tools
                    .denied()
                    .iter()
                    .chain(self.tools.denied())
                    .cloned()
                    .collect();
                agent.tools.deny = (!denied.is_empty()).then(|| denied.into_iter().collect());
            }
            next = agent.fallback.as_deref_mut();
        }
    }
}
