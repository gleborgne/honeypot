//! The registry of the agents of the execution: register, follow, stop, write to.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use honeypot_config::model::PermissionPolicy;
use honeypot_core::{ExecutionEvent, StepId};

use crate::error::EngineError;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, AgentMail, AgentStatus, Role};

use crate::execution::restart::Saved;
use crate::execution::team::{Crew, Grant, Team};
use crate::execution::worktrees::Place;

use super::{ExecutionCtx, Scope};

/// A new agent run ([`ExecutionCtx::register_agent`]).
pub(crate) struct NewAgent<'a> {
    pub name: &'a str,
    pub step: &'a StepId,
    pub role: Role,
    pub scope: &'a Scope,
    pub place: Place,
    pub repo: Option<String>,
    pub parent: Option<AgentId>,
    pub label: Option<String>,
    pub depth: u32,
    pub crew: Arc<Crew>,
    pub bounded_by: Option<AgentId>,
    pub key: Option<String>,
    /// What its parent asked for.
    pub prompt: Option<String>,
    /// The agent it was before the service restarted: it keeps its id, and is already in
    /// the journal.
    pub saved: Option<&'a Saved>,
}

/// What the driver of a registered agent needs.
pub(crate) struct Registered {
    pub id: AgentId,
    pub slot: Arc<AgentSlot>,
    pub team: Arc<Team>,
    pub workdir: PathBuf,
}

pub(crate) struct AgentEntry {
    pub info: AgentInfo,
    pub slot: Arc<AgentSlot>,
    pub scope: Scope,
    pub place: Place,
    pub workdir: PathBuf,
    pub mailbox: Vec<AgentMail>,
    /// The agents it created.
    pub team: Arc<Team>,
    /// What it may create.
    pub crew: Arc<Crew>,
    /// Levels below the first agent of the step.
    pub depth: u32,
    /// The agent whose permissions cap its own.
    pub bounded_by: Option<AgentId>,
    /// What its children cannot exceed (set with `permissions`).
    pub grant: Option<Grant>,
    /// Policy of the resolved agent currently running (set at each session start,
    /// so a quota fallback brings its own policy).
    pub permissions: PermissionPolicy,
    /// Input side of the agent's harness session, while one runs (human messages).
    pub live: Option<crate::messages::LiveSession>,
}

impl ExecutionCtx {
    // -----------------------------------------------------------------------
    // Agents
    // -----------------------------------------------------------------------

    pub fn register_agent(&self, new: NewAgent<'_>) -> Result<Registered, EngineError> {
        let NewAgent {
            name,
            step,
            role,
            scope,
            place,
            repo,
            parent,
            label,
            depth,
            crew,
            bounded_by,
            key,
            prompt,
            saved,
        } = new;
        let workdir = place.workspace.dir_for(repo.as_deref())?;
        let id = match saved {
            Some(saved) => saved.id.clone(),
            None => {
                let n = self.next_agent.fetch_add(1, Ordering::SeqCst);
                AgentId::from(format!("{name}-{n}"))
            }
        };
        let slot = Arc::new(AgentSlot::new());
        let team = Arc::new(Team::default());
        // Journaled so the lanes of an ended execution can be rebuilt (`projection::lanes`).
        if saved.is_none() {
            self.append(ExecutionEvent::AgentRegistered {
                step: step.clone(),
                agent: id.to_string(),
                name: name.to_owned(),
                role,
                repo: repo.clone(),
                parent: parent.as_ref().map(ToString::to_string),
                label: label.clone(),
                worktree: place.worktree.clone(),
                key,
                prompt,
            })?;
        }
        lock(&self.agents).insert(
            id.clone(),
            AgentEntry {
                info: AgentInfo {
                    id: id.clone(),
                    name: saved
                        .and_then(|s| s.running_as.clone())
                        .unwrap_or_else(|| name.to_owned()),
                    step: step.clone(),
                    role,
                    status: saved.map_or(AgentStatus::Queued, |s| s.status),
                    repo,
                    parent,
                    label,
                    worktree: match saved {
                        Some(saved) => saved.worktree.clone(),
                        None => place.worktree.clone(),
                    },
                    progress: saved.and_then(|s| s.progress.clone()),
                },
                slot: Arc::clone(&slot),
                scope: scope.clone(),
                place,
                workdir: workdir.clone(),
                mailbox: Vec::new(),
                team: Arc::clone(&team),
                crew,
                depth,
                bounded_by,
                grant: None,
                permissions: PermissionPolicy::default(),
                live: None,
            },
        );
        Ok(Registered {
            id,
            slot,
            team,
            workdir,
        })
    }

    /// A resumed execution numbers its new agent runs after the ones its journal holds,
    /// so their ids (`dev-3`) never collide.
    pub fn skip_agent_ids(&self, used: u64) {
        self.next_agent.fetch_max(used + 1, Ordering::SeqCst);
    }

    /// Journals where the agent is in its work, when it moved.
    pub fn set_agent_progress(
        &self,
        id: &AgentId,
        progress: honeypot_core::Progress,
    ) -> Result<(), EngineError> {
        let step = self
            .with_agent(id, |e| {
                let moved = e.info.progress.as_ref() != Some(&progress);
                e.info.progress = Some(progress.clone());
                moved.then(|| e.info.step.clone())
            })
            .flatten();
        match step {
            Some(step) => self.append(ExecutionEvent::AgentProgress {
                step,
                agent: id.to_string(),
                progress,
            }),
            None => Ok(()),
        }
    }

    pub fn set_agent_status(&self, id: &AgentId, status: AgentStatus) {
        let changed = {
            let mut agents = lock(&self.agents);
            match agents.get_mut(id) {
                Some(entry) if entry.info.status != status => {
                    entry.info.status = status;
                    Some(entry.info.step.clone())
                }
                _ => None,
            }
        };
        if let Some(step) = changed
            && let Err(e) = self.append(ExecutionEvent::AgentStatusChanged {
                step,
                agent: id.to_string(),
                status,
            })
        {
            tracing::warn!(agent = %id, error = %e, "journaling the agent status");
        }
    }

    pub fn with_agent<R>(&self, id: &AgentId, f: impl FnOnce(&mut AgentEntry) -> R) -> Option<R> {
        lock(&self.agents).get_mut(id).map(f)
    }

    pub fn agents(&self) -> Vec<AgentInfo> {
        lock(&self.agents)
            .values()
            .map(|e| e.info.clone())
            .collect()
    }

    /// Unfinished agents of the steps `of` accepts, with their slot and their own agents.
    pub fn live_agents(
        &self,
        of: impl Fn(&StepId) -> bool,
    ) -> Vec<(AgentId, Arc<AgentSlot>, Arc<Team>)> {
        lock(&self.agents)
            .values()
            .filter(|e| of(&e.info.step) && e.info.status.is_live())
            .map(|e| (e.info.id.clone(), Arc::clone(&e.slot), Arc::clone(&e.team)))
            .collect()
    }

    /// Stops what still runs (cancellation): sub-agent tasks are aborted, every
    /// scheduler slot goes back, unfinished agents are marked failed.
    pub async fn shutdown_agents(&self) {
        let entries: Vec<(AgentId, Arc<AgentSlot>)> = {
            let _guard = lock(&self.spawn_lock);
            lock(&self.agents)
                .values()
                .map(|e| {
                    e.team.shut_down();
                    (e.info.id.clone(), Arc::clone(&e.slot))
                })
                .collect()
        };
        for (id, slot) in entries {
            slot.release().await;
            if let Some(entry) = lock(&self.agents).get_mut(&id)
                && entry.info.status.is_live()
            {
                entry.info.status = AgentStatus::Failed;
            }
        }
    }

    /// Delivers a message to every live agent whose id or name is `to`.
    /// Returns the recipients.
    pub fn deliver(&self, from: &AgentInfo, to: &str, text: &str) -> Vec<AgentId> {
        let mut agents = lock(&self.agents);
        let mut recipients = Vec::new();
        for entry in agents.values_mut() {
            let matches = entry.info.id.as_str() == to || entry.info.name == to;
            if matches && entry.info.status.is_live() && entry.info.id != from.id {
                entry.mailbox.push(AgentMail {
                    from: from.id.clone(),
                    from_name: from.name.clone(),
                    text: text.to_owned(),
                });
                entry.team.wake.notify_one();
                recipients.push(entry.info.id.clone());
            }
        }
        recipients
    }

    /// Delivers a message from another run of the task to the first agents of this one.
    /// Returns the recipients.
    pub fn deliver_from_run(&self, from: &str, text: &str) -> Vec<AgentId> {
        let mut agents = lock(&self.agents);
        let mut recipients = Vec::new();
        for entry in agents.values_mut() {
            if entry.info.parent.is_none() && entry.info.status.is_live() {
                entry.mailbox.push(AgentMail {
                    from: AgentId::from(from),
                    from_name: from.to_owned(),
                    text: text.to_owned(),
                });
                entry.team.wake.notify_one();
                recipients.push(entry.info.id.clone());
            }
        }
        recipients
    }
}
