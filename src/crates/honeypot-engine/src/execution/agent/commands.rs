//! What an agent or a chat offers after a `/`. The harness is asked in a session of its own: the
//! conversation goes on, or stays over, and its journal is only read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use honeypot_config::ResolvedOrchestration;
use honeypot_config::resolve::{ResolvedAgent, ResolvedStep};
use honeypot_core::projection::ExecutionState;
use honeypot_core::{ExecutionId, Projection, SlashCommand, StepId};
use honeypot_harness::{HarnessError, SessionSpec};
use honeypot_store::TaskLayout;

use crate::chat::ChatSpec;
use crate::error::EngineError;
use crate::execution::launch::journal_events;
use crate::execution::restart::{self, Saved};
use crate::execution::{ENV_AGENT, Engine};

use super::skill_sources;

impl Engine {
    /// The commands of a free chat, started or not.
    pub async fn chat_commands(&self, spec: &ChatSpec) -> Result<Vec<SlashCommand>, EngineError> {
        self.commands_of(&spec.agent, spec.home.clone(), spec.repos.clone())
            .await
    }

    /// The commands of an agent of an execution, at work or not.
    pub async fn agent_commands(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
        agent: &str,
    ) -> Result<Vec<SlashCommand>, EngineError> {
        let path = folder.run_events(execution);
        let scratch = folder.run_dir(execution).join("workspace");
        let (execution, agent) = (execution.clone(), agent.to_owned());
        let (definition, workdir, others) = tokio::task::spawn_blocking(move || {
            if !path.exists() {
                return Err(EngineError::UnknownExecution(execution));
            }
            let events = journal_events(&path)?;
            let state = ExecutionState::replay(&events);
            let saved = restart::fold(&events)
                .into_iter()
                .find(|s| s.id.as_str() == agent)
                .ok_or(EngineError::UnknownAgent(agent))?;
            let resolved: ResolvedOrchestration =
                serde_json::from_value(state.resolved_config.clone())?;
            let definition = definition_of(&resolved, &saved)
                .ok_or_else(|| EngineError::Invalid(restart::no_profile(&saved.name)))?;
            let (workdir, others) = dirs_of(&state, &saved, scratch);
            if !workdir.is_dir() {
                return Err(EngineError::WorkspaceGone);
            }
            Ok((definition, workdir, others))
        })
        .await
        .map_err(|e| EngineError::Invalid(e.to_string()))??;
        self.commands_of(&definition, workdir, others).await
    }

    async fn commands_of(
        &self,
        agent: &ResolvedAgent,
        workdir: PathBuf,
        additional_dirs: Vec<PathBuf>,
    ) -> Result<Vec<SlashCommand>, EngineError> {
        let kind = agent.harness;
        let harness = self
            .services
            .harnesses
            .get(kind)
            .ok_or_else(|| EngineError::Invalid(format!("no harness registered for {kind}")))?;
        let mut env = BTreeMap::from([(ENV_AGENT.to_owned(), agent.name.clone())]);
        crate::git_env::add_platform_git_config(&mut env);
        let spec = SessionSpec {
            workdir,
            additional_dirs,
            command: agent.command.clone(),
            env,
            user_settings: agent.user_settings,
            skills: skill_sources(agent),
            tools: agent.tools.clone(),
            ..SessionSpec::default()
        };
        harness.commands(spec).await.map_err(|e| match e {
            HarnessError::Unsupported(_) => EngineError::NotSupported("list its commands"),
            e => EngineError::Invalid(format!("cannot list the commands: {e}")),
        })
    }
}

/// Where the agent works, then the other repositories.
fn dirs_of(state: &ExecutionState, saved: &Saved, scratch: PathBuf) -> (PathBuf, Vec<PathBuf>) {
    // The folder of a merged worktree is gone: the agent goes on in the one of the run.
    let worktree = saved.worktree.as_ref().and_then(|name| {
        state
            .worktrees
            .iter()
            .find(|w| w.name == *name && !w.integrated)
    });
    let repos: Vec<(&str, &PathBuf)> = match (worktree, &state.workspace) {
        (Some(w), _) => w.repos.iter().map(|r| (&*r.name, &r.workdir)).collect(),
        (None, Some(w)) => w.repos.iter().map(|r| (&*r.name, &r.workdir)).collect(),
        (None, None) => Vec::new(),
    };
    let own = saved
        .repo
        .as_ref()
        .and_then(|repo| repos.iter().position(|(name, _)| name == repo))
        .unwrap_or(0);
    let workdir = repos.get(own).map_or(scratch, |(_, dir)| (*dir).clone());
    let others = repos
        .iter()
        .enumerate()
        .filter(|(n, _)| *n != own)
        .map(|(_, (_, dir))| (*dir).clone())
        .collect();
    (workdir, others)
}

/// The definition `saved` last ran: the one of its step first, then any of that name.
pub(in crate::execution) fn definition_of(
    resolved: &ResolvedOrchestration,
    saved: &Saved,
) -> Option<ResolvedAgent> {
    let mut found = Vec::new();
    collect(&resolved.root.steps, "", &mut found);
    let own_step = |step: &StepId| *step == saved.step;
    let candidates = || {
        let own = found.iter().filter(|(step, _)| own_step(step));
        let rest = found.iter().filter(|(step, _)| !own_step(step));
        own.chain(rest)
            .map(|(_, agent)| *agent)
            .chain(&resolved.agents)
    };
    let named = |name: &str| candidates().find_map(|agent| restart::running_as(agent, name));
    saved
        .running_as
        .as_deref()
        .and_then(named)
        .or_else(|| named(&saved.name))
}

/// The agents of the steps, with the journal id of their step.
fn collect<'a>(
    steps: &'a [ResolvedStep],
    prefix: &str,
    out: &mut Vec<(StepId, &'a ResolvedAgent)>,
) {
    for step in steps {
        let id = || StepId::from(format!("{prefix}{}", step.id()));
        match step {
            ResolvedStep::Agent(s) => out.push((id(), &s.agent)),
            ResolvedStep::Supervised(s) => {
                out.push((id(), &s.supervisor));
                out.extend(s.allowed_agents.iter().map(|agent| (id(), agent)));
            }
            ResolvedStep::Loop(s) => collect(&s.steps, prefix, out),
            ResolvedStep::Orchestration(s) => {
                collect(&s.scope.steps, &format!("{prefix}{}.", s.id), out);
            }
            ResolvedStep::HumanGate(_) | ResolvedStep::Action(_) => {}
        }
    }
}
