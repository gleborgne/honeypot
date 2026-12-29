//! The settings of an agent that does not work: a message takes its conversation up again, so the
//! human sees and chooses beforehand what it will run with.

use std::collections::BTreeMap;

use honeypot_config::ResolvedOrchestration;
use honeypot_core::projection::ExecutionState;
use honeypot_core::{
    EventEnvelope, ExecutionEvent, ExecutionId, Projection, SessionSettings, SettingsChange,
};
use honeypot_harness::LiveSettings;
use honeypot_store::TaskLayout;

use crate::error::EngineError;
use crate::journal::Journal;
use crate::permissions;
use crate::sync::lock;
use crate::tools::Role;
use crate::turns::{check_change, wanted};
use crate::unread::Sent;

use super::Engine;
use super::agent::{definition_of, effort_name};
use super::launch::journal_events;
use super::restart::{self, Saved};

/// What an agent will run with when it takes its conversation up again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AtRest {
    /// `None`: the one its harness chooses.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Its rules already let it do everything without asking.
    pub full_access: bool,
}

/// [`AtRest`] of each agent of a run, by its id. An agent whose profile is gone is left out.
pub fn at_rest(events: &[EventEnvelope<ExecutionEvent>]) -> BTreeMap<String, AtRest> {
    let Some(resolved) = resolved(events) else {
        return BTreeMap::new();
    };
    let agents = restart::fold(events);
    let of = |saved: &Saved| {
        let definition = definition_of(&resolved, saved)?;
        let defaults = LiveSettings {
            model: definition.model.clone(),
            effort: effort_name(&definition),
        };
        let LiveSettings { model, effort } = wanted(&saved.settings, &defaults);
        Some(AtRest {
            model,
            effort,
            full_access: has_full_access(&resolved, &agents, saved),
        })
    };
    agents
        .iter()
        .filter_map(|saved| Some((saved.id.to_string(), of(saved)?)))
        .collect()
}

fn resolved(events: &[EventEnvelope<ExecutionEvent>]) -> Option<ResolvedOrchestration> {
    serde_json::from_value(ExecutionState::replay(events).resolved_config).ok()
}

/// The rights of the agents above cap those of `saved`, except below a supervisor: its agents
/// keep their own.
fn has_full_access(resolved: &ResolvedOrchestration, agents: &[Saved], saved: &Saved) -> bool {
    let mut current = saved;
    // Never longer than the list, even if a journal were wrong.
    for _ in agents {
        let full = definition_of(resolved, current)
            .is_some_and(|agent| permissions::is_full_access(&agent.permissions));
        if !full {
            return false;
        }
        let parent = (current.parent.as_ref())
            .and_then(|id| agents.iter().find(|s| s.id == *id))
            .filter(|parent| parent.role != Role::Supervisor);
        match parent {
            Some(parent) => current = parent,
            None => return true,
        }
    }
    false
}

impl Engine {
    /// [`Engine::change_settings`] for an agent that does not work, in memory or not: it takes
    /// them with its next message. The caller holds the gate of the task.
    pub fn change_settings_at_rest(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
        agent: &str,
        change: &SettingsChange,
    ) -> Result<SessionSettings, EngineError> {
        let _guard = lock(&self.services.reopening);
        let path = folder.run_events(execution);
        if !path.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let events = journal_events(&path)?;
        let saved = restart::fold(&events)
            .into_iter()
            .find(|s| s.id.as_str() == agent)
            .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?;
        let resolved = resolved(&events)
            .ok_or_else(|| EngineError::Invalid(restart::no_profile(&saved.name)))?;
        let definition = definition_of(&resolved, &saved)
            .ok_or_else(|| EngineError::Invalid(restart::no_profile(&saved.name)))?;
        let controls = super::agent::controls(
            self.controls(definition.harness),
            &definition,
            resolved.read_only,
        );
        check_change(change, controls)?;
        let settings = saved.settings.with(change);
        if settings == saved.settings {
            return Ok(settings);
        }
        let event = ExecutionEvent::AgentSettingsChanged {
            step: saved.step.clone(),
            agent: agent.to_owned(),
            settings: settings.clone(),
        };
        match self.services.execution(execution) {
            // Another agent of the run works: the journal is open.
            Some(ctx) => {
                ctx.append(event)?;
                ctx.with_agent(&saved.id, |e| e.settings = settings.clone());
            }
            None => {
                Journal::open(&path, execution.clone(), self.services.events.clone())?
                    .append(event)?;
            }
        }
        Ok(settings)
    }

    /// [`Engine::remove_message`] for an agent that may not work any more, or not yet again: a
    /// message left in the journal of its run waits for it there. `false`: it was read, or taken
    /// back before.
    pub fn take_back_message(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
        agent: &str,
        message: &str,
    ) -> Result<bool, EngineError> {
        let taken = |removed: Result<(), EngineError>| match removed {
            Ok(()) => Ok(true),
            Err(EngineError::MessageDelivered(_)) => Ok(false),
            Err(e) => Err(e),
        };
        match self.remove_message(execution, agent, message) {
            Err(
                EngineError::UnknownExecution(_)
                | EngineError::UnknownAgent(_)
                | EngineError::AgentNotRunning(_),
            ) => {}
            removed => return taken(removed),
        }
        let _guard = lock(&self.services.reopening);
        let path = folder.run_events(execution);
        if !path.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let events = journal_events(&path)?;
        if !Sent::of(&events, agent).waits(message) {
            return Ok(false);
        }
        let saved = restart::fold(&events)
            .into_iter()
            .find(|s| s.id.as_str() == agent)
            .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?;
        let event = ExecutionEvent::HumanMessageRemoved {
            step: saved.step.clone(),
            agent: agent.to_owned(),
            message: message.to_owned(),
        };
        let Some(ctx) = self.services.execution(execution) else {
            Journal::open(&path, execution.clone(), self.services.events.clone())?.append(event)?;
            return Ok(true);
        };
        // Between two sessions, its mailbox is in memory.
        match ctx.take_back_early(&saved.id, message, event.clone())? {
            Some(inbox) => taken(inbox.remove(message, || ctx.append(event))),
            None => Ok(true),
        }
    }
}
