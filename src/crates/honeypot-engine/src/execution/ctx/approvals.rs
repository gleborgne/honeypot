//! Permission requests: the verdict of the policy, the human's decision, what is learned.

use std::collections::HashSet;

use honeypot_config::model::{PermissionMode, PermissionPolicy, PermissionRule};
use honeypot_core::answered::DeviceRef;
use honeypot_core::{
    AccessMode, ExecutionEvent, LearnScope, PermissionDecision, RequestId, SessionSettings, StepId,
};
use tokio::sync::oneshot;

use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::permissions::{self, Category, PolicyVerdict, folders};
use crate::scheduler::WaitReason;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::AgentId;

use super::{ExecutionCtx, Pending, PendingTx};

/// Key of `ExecutionCtx::learned` for the rules learned for the whole project (every agent).
/// Agent names are file-name-like and never empty, so it cannot collide.
const PROJECT_LEARNED: &str = "";

/// Permissions learned during the execution ("allow always"), per agent name.
#[derive(Default, Clone)]
pub(super) struct Learned {
    policy: PermissionPolicy,
    /// Tools fitting no policy category, allowed by name.
    tools: HashSet<String>,
}

impl ExecutionCtx {
    /// Judges a permission request against the policy of the agent run `agent`
    /// and what it learned during this execution. Deny wins. An agent created by another
    /// one never gets more than its parent: the strictest policy of the chain counts. The
    /// access mode the human chose for this agent then moves what asks, not what is denied. A
    /// command that starts an agent out of HoneyPot's sight is denied, unless a rule names it.
    pub fn policy_verdict(
        &self,
        agent: &AgentId,
        tool: &str,
        input: &serde_json::Value,
    ) -> PolicyVerdict {
        let Some((name, policy, mode)) = self.with_agent(agent, |e| {
            (e.info.name.clone(), e.permissions.clone(), e.settings.mode)
        }) else {
            return PolicyVerdict::Ask;
        };
        let (workspace, artifacts) = self.dirs_of(agent).unwrap_or_default();
        let dirs = permissions::Dirs {
            workspace: &workspace,
            artifacts: &artifacts,
        };
        if self.resolved.read_only {
            // Whatever its file, its mode or its habits say.
            let mut reached = lock(&self.reached);
            return permissions::read_only::decide(tool, input, &dirs, &mut reached);
        }
        if tool == "Delete" && permissions::writes_artifacts("Write", input, &dirs) {
            return PolicyVerdict::Deny;
        }
        let verdicts: Vec<PolicyVerdict> = std::iter::once(policy)
            .chain(self.bounding_policies(agent))
            .map(|policy| {
                if permissions::launches::starts_unnamed_agent(&policy, tool, input) {
                    return PolicyVerdict::Deny;
                }
                permissions::evaluate(&policy, tool, input, &dirs)
            })
            .collect();
        let rules = if verdicts.contains(&PolicyVerdict::Deny) {
            PolicyVerdict::Deny
        } else if verdicts.contains(&PolicyVerdict::Ask) {
            PolicyVerdict::Ask
        } else {
            PolicyVerdict::Allow
        };
        let learned = || {
            let learned = self.learned_by(&name);
            let by_name =
                learned.tools.contains(tool) && permissions::categorize(tool, input).is_empty();
            by_name || permissions::allowed_by(&learned.policy, tool, input, &dirs)
        };
        permissions::access::decide(mode, rules, learned, tool, input, &dirs)
    }

    /// What an agent can do instead of the write HoneyPot refused it. `None`: nothing special,
    /// its rules or the human said no.
    pub fn instead_of(
        &self,
        agent: &AgentId,
        tool: &str,
        input: &serde_json::Value,
    ) -> Option<String> {
        let (workspace, artifacts) = self.dirs_of(agent)?;
        let dirs = permissions::Dirs {
            workspace: &workspace,
            artifacts: &artifacts,
        };
        let write = if tool == "Delete" { "Write" } else { tool };
        if self.resolved.read_only || !permissions::writes_artifacts(write, input, &dirs) {
            return None;
        }
        Some(format!(
            "HoneyPot keeps this folder: no agent writes there directly, even with full access. \
             This is not a decision of the user, and your work can go on. To write an artifact, \
             call `write_artifact` with its name and its content. To publish a report, call \
             `publish_document` with the text in `content`, or write the file in `{}` and give \
             its `path`.",
            self.folder.run_drafts(&self.id).display()
        ))
    }

    /// The rules of `agent` leave nothing to ask: full access, for it and for the agents that
    /// cap it.
    pub fn has_full_access(&self, agent: &AgentId) -> bool {
        self.with_agent(agent, |e| e.permissions.clone())
            .is_some_and(|own| {
                permissions::is_full_access(&own)
                    && self
                        .bounding_policies(agent)
                        .iter()
                        .all(permissions::is_full_access)
            })
    }

    /// Only open Codex in a writing run, with full access from the effective mode or rules.
    /// Keep a sandbox when any effective policy explicitly denies a category.
    pub fn codex_full_access(&self, agent: &AgentId) -> bool {
        if self.resolved.read_only || !self.works_without_asking(agent) {
            return false;
        }
        let Some(own) = self.with_agent(agent, |entry| entry.permissions.clone()) else {
            return false;
        };
        std::iter::once(own)
            .chain(self.bounding_policies(agent))
            .all(|policy| {
                [
                    policy.edit_files,
                    policy.run_commands,
                    policy.network,
                    policy.delete_files,
                    policy.git_push,
                ]
                .into_iter()
                .all(|rule| rule != Some(PermissionRule::Mode(PermissionMode::Deny)))
            })
    }

    fn works_without_asking(&self, agent: &AgentId) -> bool {
        match self.with_agent(agent, |e| e.settings.mode) {
            Some(AccessMode::Full) => true,
            Some(AccessMode::FollowRules) => self.has_full_access(agent),
            _ => false,
        }
    }

    /// `child`, created by `parent`, asks the human for nothing when its parent does not
    /// either: the person already gave this work full access. What the profile of the child
    /// denies stays denied. Journaled, so that it shows on the screen and survives a restart.
    pub fn inherit_access(&self, parent: &AgentId, child: &AgentId) -> Result<(), EngineError> {
        if self.resolved.read_only || !self.works_without_asking(parent) {
            return Ok(());
        }
        let Some((step, settings)) = self.with_agent(child, |e| {
            let settings = SessionSettings {
                mode: AccessMode::Full,
                ..e.settings.clone()
            };
            (e.info.step.clone(), settings)
        }) else {
            return Ok(());
        };
        // Journal first: a mode must never be wider than what the journal says.
        self.append(ExecutionEvent::AgentSettingsChanged {
            step,
            agent: child.to_string(),
            settings: settings.clone(),
        })?;
        self.with_agent(child, |e| e.settings = settings);
        Ok(())
    }

    /// The access mode of `agent` changed: what it had asked before, and would not ask any
    /// more, is allowed.
    pub fn settle_asked(&self, agent: &AgentId) {
        let mut asked: Vec<_> = lock(&self.pending)
            .iter()
            .filter(|(_, p)| p.agent.as_ref() == Some(agent))
            .filter_map(|(id, p)| Some((id.clone(), p.permission.clone()?)))
            .collect();
        // One that is not in the journal yet looks at the new mode by itself.
        (self.journal).with_state(|s| asked.retain(|(id, _)| s.pending.contains_key(id)));
        for (request, (tool, input)) in asked {
            if self.policy_verdict(agent, &tool, &input) != PolicyVerdict::Allow {
                continue;
            }
            let answer = PermissionDecision::AllowOnce;
            // The human may have answered meanwhile.
            if let Err(e) = self.answer_permission(&request, answer, None, None) {
                tracing::debug!(%agent, error = %e, "settling a permission request");
            }
        }
    }

    /// What the agent named `name` learned, with what the whole project did.
    fn learned_by(&self, name: &str) -> Learned {
        let all = lock(&self.learned);
        let mut learned = all.get(name).cloned().unwrap_or_default();
        if let Some(project) = all.get(PROJECT_LEARNED) {
            learned.policy = learned.policy.with_learned(&project.policy);
            learned.tools.extend(project.tools.iter().cloned());
        }
        learned
    }

    /// The policies of the agents that cap `agent`, nearest first.
    fn bounding_policies(&self, agent: &AgentId) -> Vec<PermissionPolicy> {
        let agents = lock(&self.agents);
        let mut out = Vec::new();
        let mut current = agents.get(agent).and_then(|e| e.bounded_by.as_ref());
        while let Some(entry) = current.and_then(|id| agents.get(id)) {
            out.push(entry.permissions.clone());
            current = entry.bounded_by.as_ref();
        }
        out
    }

    /// Decides a permission request: by policy when it covers the request
    /// (not journaled, only traced), otherwise journals a `PermissionRequested`
    /// and waits for the human (slot given back).
    pub async fn ask_permission(
        &self,
        step: &StepId,
        agent: &str,
        tool: &str,
        input: serde_json::Value,
        slot: Option<&AgentSlot>,
    ) -> Result<PermissionDecision, EngineError> {
        let agent_id = AgentId::from(agent);
        match self.policy_verdict(&agent_id, tool, &input) {
            PolicyVerdict::Allow => {
                tracing::debug!(%agent, tool, "permission allowed by policy");
                return Ok(PermissionDecision::AllowOnce);
            }
            PolicyVerdict::Deny => {
                tracing::debug!(%agent, tool, "permission denied by policy");
                return Ok(PermissionDecision::Deny);
            }
            PolicyVerdict::Ask => {}
        }
        let request = RequestId::new();
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(
            request.clone(),
            Pending {
                tx: PendingTx::Permission(tx),
                step: step.clone(),
                agent: Some(agent_id.clone()),
                prompt: format!("{tool}: {input}"),
                permission: Some((tool.to_owned(), input.clone())),
            },
        );
        if let Err(e) = self.append(ExecutionEvent::PermissionRequested {
            request: request.clone(),
            step: step.clone(),
            agent: agent.to_owned(),
            tool: tool.to_owned(),
            input,
        }) {
            lock(&self.pending).remove(&request);
            return Err(e);
        }
        // The human may have opened its access while it was asking.
        self.settle_asked(&agent_id);
        let decision = match slot {
            Some(slot) => slot.wait(WaitReason::Permission, rx).await,
            None => rx.await,
        };
        decision.map_err(|_| EngineError::Invalid(format!("request {request} was dropped")))
    }

    /// Answers a request. `folder`: "always" covers this folder, not only the file asked.
    pub fn answer_permission(
        &self,
        request: &RequestId,
        decision: PermissionDecision,
        folder: Option<&str>,
        device: Option<DeviceRef>,
    ) -> Result<(), EngineError> {
        let mut pending = lock(&self.pending);
        let asked = match pending.get(request) {
            None => return Err(EngineError::UnknownRequest(request.clone())),
            Some(p) if matches!(p.tx, PendingTx::Human(_)) => {
                return Err(EngineError::WrongAnswerKind(request.clone()));
            }
            Some(p) => p.permission.as_ref(),
        };
        // Judged before the answer is written: a refused folder leaves the request open.
        let rules = match (asked, folder) {
            (Some((tool, input)), Some(folder)) => {
                let places = folders::Places::here(None);
                let rule = folders::rule(tool, input, folder, &places).ok_or_else(|| {
                    EngineError::Invalid(format!("folder {folder} cannot be allowed here"))
                })?;
                vec![rule]
            }
            (Some((tool, input)), None) => permissions::learned_rules(tool, input),
            (None, _) => Vec::new(),
        };
        self.append(ExecutionEvent::PermissionAnswered {
            request: request.clone(),
            decision,
            device,
        })?;
        let Some(entry) = pending.remove(request) else {
            return Ok(());
        };
        drop(pending);
        if let Some(scope) = decision.learn_scope()
            && let (Some(agent), Some((tool, _))) = (&entry.agent, &entry.permission)
        {
            self.learn(&entry.step, agent, tool, rules, scope);
        }
        if let PendingTx::Permission(tx) = entry.tx {
            let _ = tx.send(decision);
        }
        Ok(())
    }

    /// "Allow always": the agent (by name), or every agent of the execution for the
    /// project scope, keeps the rule for the rest of the execution, and
    /// [`EngineEvent::PermissionLearned`] lets the service persist it.
    fn learn(
        &self,
        step: &StepId,
        agent: &AgentId,
        tool: &str,
        rules: Vec<(Category, PermissionRule)>,
        scope: LearnScope,
    ) {
        let Some(name) = self.with_agent(agent, |e| e.info.name.clone()) else {
            return;
        };
        let rule = rules
            .into_iter()
            .fold(PermissionPolicy::default(), |policy, (category, rule)| {
                policy.with_learned(&category.policy_with(rule))
            });
        {
            let mut learned = lock(&self.learned);
            let key = match scope {
                LearnScope::Agent => name.clone(),
                LearnScope::Project => PROJECT_LEARNED.to_owned(),
            };
            let entry = learned.entry(key).or_default();
            entry.policy = entry.policy.with_learned(&rule);
            if rule.is_empty() {
                entry.tools.insert(tool.to_owned());
            }
        }
        self.emit(EngineEvent::PermissionLearned {
            execution: self.id.clone(),
            step: step.clone(),
            agent: name,
            tool: tool.to_owned(),
            rule,
            scope,
        });
    }
}
