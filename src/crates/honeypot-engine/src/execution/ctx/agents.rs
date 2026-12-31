//! The registry of the agents of the execution: register, follow, stop, write to.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use honeypot_config::model::PermissionPolicy;
use honeypot_core::{
    ContextUse, ExecutionEvent, HarnessKind, PlanStatus, PlanStep, RunsOn, SessionControls,
    SessionSettings, StepId,
};
use honeypot_harness::LiveSettings;

use tokio::task::AbortHandle;

use crate::error::EngineError;
use crate::mailbox::Mailbox;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, AgentMail, AgentStatus, Role, ToolError};
use crate::turns::{ContextMeter, wanted};

use crate::execution::agent::AgentRun;
use crate::execution::mail::question::Asked;
use crate::execution::restart::Saved;
use crate::execution::team::{Crew, Grant, Needs, Team};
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
    pub needs: Needs,
    /// What its parent chose instead of what the profile says.
    pub runs_on: RunsOn,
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
    /// The agent whose answer it waits for, in `send_message`.
    pub asks: Option<Asked>,
    /// The last of the waiting messages it was told of, without receiving them.
    pub told_mail: Option<String>,
    /// The reminder HoneyPot holds for it, and when the work below it last moved.
    pub(super) news: super::reminders::News,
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
    /// What its harness session takes. `None`: it has none, nobody can write to it.
    pub live: Option<crate::messages::LiveSession>,
    /// What the human sends to it, whether a session runs or not.
    pub inbox: Arc<Mailbox>,
    /// What its harness lets the human do.
    pub controls: SessionControls,
    /// What the human chose for it.
    pub settings: SessionSettings,
    /// Model and effort of its definition.
    pub defaults: LiveSettings,
    pub context: ContextMeter,
    /// Its harness keeps a to-do list that is not over: what it reports does not replace it.
    pub follows_plan: bool,
    /// The last human message that opened this agent's request, including retries.
    request: Option<String>,
    /// The harness of its last session.
    pub harness: Option<HarnessKind>,
    /// Nothing is left of its account: it waits for credit, or for another account.
    pub out_of_credit: bool,
}

/// Whether a to-do list has work left.
fn is_open(steps: &[PlanStep]) -> bool {
    steps.iter().any(|s| s.status != PlanStatus::Completed)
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
            needs,
            runs_on,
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
                optional: needs.optional,
                early_result: needs.early,
                worker: needs.worker,
                runs_on,
            })?;
        }
        // The end of the service ended its process, for the journal as well: it lives again.
        if let Some(saved) = saved.filter(|s| s.status.is_live()) {
            self.append(ExecutionEvent::AgentStatusChanged {
                step: step.clone(),
                agent: id.to_string(),
                status: saved.status,
            })?;
        }
        let unread = saved.map_or_else(Vec::new, |s| {
            s.unread(&self.folder.run_attachments(&self.id))
        });
        let inbox = Arc::new(Mailbox::new(id.to_string()));
        let mut agents = lock(&self.agents);
        // What the journal said of them is older than what the human did since the run came back.
        let taken_back = lock(&self.taken_back).clone();
        inbox.put_back(
            unread
                .into_iter()
                .filter(|m| !taken_back.contains(&m.id))
                .collect(),
        );
        agents.insert(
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
                    worker: needs.worker,
                    progress: saved.and_then(|s| s.progress.clone()),
                },
                slot: Arc::clone(&slot),
                scope: scope.clone(),
                place,
                workdir: workdir.clone(),
                asks: None,
                told_mail: None,
                news: Default::default(),
                mailbox: saved.map_or_else(Vec::new, |s| self.waiting_mail(s.id.as_str())),
                team: Arc::clone(&team),
                crew,
                depth,
                bounded_by,
                grant: None,
                permissions: PermissionPolicy::default(),
                live: None,
                inbox,
                controls: SessionControls::default(),
                settings: saved.map(|s| s.settings.clone()).unwrap_or_default(),
                defaults: LiveSettings::default(),
                context: ContextMeter::new(saved.map(|s| s.context).unwrap_or_default()),
                follows_plan: false,
                request: saved.and_then(|s| s.request.clone()),
                harness: None,
                out_of_credit: false,
            },
        );
        drop(agents);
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

    pub fn start_agent_request(&self, id: &AgentId, message: &str) -> Result<bool, EngineError> {
        self.with_agent(id, |entry| {
            if entry.request.as_deref() == Some(message) {
                return Ok(false);
            }
            self.append(ExecutionEvent::AgentPlanReset {
                step: entry.info.step.clone(),
                agent: id.to_string(),
                message: message.to_owned(),
            })?;
            entry.info.progress = None;
            entry.request = Some(message.to_owned());
            entry.follows_plan = false;
            Ok(true)
        })
        .unwrap_or(Ok(false))
    }

    pub fn finish_agent_plan(&self, id: &AgentId) -> Result<(), EngineError> {
        self.with_agent(id, |entry| {
            if let Some(progress) = entry.info.progress.as_mut().filter(|p| !p.finished) {
                self.append(ExecutionEvent::AgentPlanFinished {
                    step: entry.info.step.clone(),
                    agent: id.to_string(),
                })?;
                progress.finish();
                entry.follows_plan = false;
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
    }

    /// The to-do list of the harness of the agent, as it stands now. An empty one leaves the
    /// last known steps, and lets the agent report others.
    pub fn set_agent_plan(&self, id: &AgentId, steps: Vec<PlanStep>) -> Result<(), EngineError> {
        let open = is_open(&steps);
        let progress = honeypot_core::Progress::of_steps(steps);
        self.with_agent(id, |e| {
            if progress != e.info.progress {
                self.save_agent_progress(id, e, progress, None)?;
            }
            e.follows_plan = open;
            Ok(())
        })
        .unwrap_or(Ok(()))
    }

    /// Journals where the agent is in its work. A report does not replace the
    /// to-do list of its harness while this list has work left. `name`: what the agent calls
    /// itself; kept only when it has no short name yet, so that it does not change on the way.
    pub fn set_agent_progress(
        &self,
        id: &AgentId,
        name: Option<String>,
        report: impl FnOnce(
            Option<&honeypot_core::Progress>,
        ) -> Result<honeypot_core::Progress, ToolError>,
    ) -> Result<bool, ToolError> {
        let (accepted, moved) = self
            .with_agent(id, |e| -> Result<_, ToolError> {
                if e.follows_plan {
                    self.save_agent_progress(id, e, None, name)?;
                    return Ok((false, false));
                }
                let progress = report(e.info.progress.as_ref())?;
                let moved = e.info.progress.as_ref() != Some(&progress);
                self.save_agent_progress(id, e, Some(progress), name)?;
                Ok((true, moved))
            })
            .unwrap_or(Ok((false, false)))?;
        if moved {
            self.told_news(id);
        }
        Ok(accepted)
    }

    fn save_agent_progress(
        &self,
        id: &AgentId,
        entry: &mut AgentEntry,
        progress: Option<honeypot_core::Progress>,
        name: Option<String>,
    ) -> Result<(), EngineError> {
        let label = name.filter(|_| entry.info.label.is_none());
        let progress =
            progress.or_else(|| label.as_ref().and(entry.info.progress.as_ref()).cloned());
        if let Some(progress) = progress {
            self.append(ExecutionEvent::AgentProgress {
                step: entry.info.step.clone(),
                agent: id.to_string(),
                progress: progress.clone(),
                label: label.clone(),
            })?;
            entry.info.progress = Some(progress);
            if label.is_some() {
                entry.info.label = label;
            }
        }
        Ok(())
    }

    pub fn set_agent_status(&self, id: &AgentId, status: AgentStatus) {
        let changed = {
            let mut agents = lock(&self.agents);
            match agents.get_mut(id) {
                Some(entry) if entry.info.status != status => {
                    entry.info.status = status;
                    // Nobody writes to it from now on.
                    let unread = if status.is_live() {
                        Vec::new()
                    } else {
                        std::mem::take(&mut entry.mailbox)
                    };
                    Some((entry.info.step.clone(), unread))
                }
                _ => None,
            }
        };
        let Some((step, unread)) = changed else {
            return;
        };
        if let Err(e) = self.append(ExecutionEvent::AgentStatusChanged {
            step,
            agent: id.to_string(),
            status,
        }) {
            tracing::warn!(agent = %id, error = %e, "journaling the agent status");
        }
        self.mail_lost(id, unread);
    }

    pub fn with_agent<R>(&self, id: &AgentId, f: impl FnOnce(&mut AgentEntry) -> R) -> Option<R> {
        lock(&self.agents).get_mut(id).map(f)
    }

    /// The human takes back a message that waits for an agent without a mailbox. `event` says it.
    /// The mailbox is given when there is one: the message is to be taken out of it.
    pub fn take_back_early(
        &self,
        id: &AgentId,
        message: &str,
        event: ExecutionEvent,
    ) -> Result<Option<Arc<Mailbox>>, EngineError> {
        // The agent cannot be registered meanwhile, with the message in its mailbox.
        let agents = lock(&self.agents);
        if let Some(entry) = agents.get(id)
            && entry.info.status.is_live()
        {
            return Ok(Some(Arc::clone(&entry.inbox)));
        }
        self.append(event)?;
        lock(&self.taken_back).insert(message.to_owned());
        Ok(None)
    }

    /// The mailbox of a registered agent (a closed one for an unknown agent).
    pub fn inbox_of(&self, id: &AgentId) -> Arc<Mailbox> {
        self.with_agent(id, |e| Arc::clone(&e.inbox))
            .unwrap_or_else(|| {
                let inbox = Mailbox::new(id.to_string());
                inbox.close();
                Arc::new(inbox)
            })
    }

    /// Model and effort the next turn of an agent runs with.
    pub fn wanted_settings(&self, id: &AgentId) -> LiveSettings {
        self.with_agent(id, |e| wanted(&e.settings, &e.defaults))
            .unwrap_or_default()
    }

    /// A fallback takes over: the model the human chose may not exist for it.
    pub fn forget_model(&self, run: &AgentRun) -> Result<(), EngineError> {
        let settings = self
            .with_agent(&run.id, |e| {
                let settings = SessionSettings {
                    mode: e.settings.mode,
                    ..SessionSettings::default()
                };
                let changed = settings != e.settings;
                e.settings = settings.clone();
                changed.then_some(settings)
            })
            .flatten();
        match settings {
            Some(settings) => self.append(ExecutionEvent::AgentSettingsChanged {
                step: run.step.clone(),
                agent: run.id.to_string(),
                settings,
            }),
            None => Ok(()),
        }
    }

    /// Journals what the context of an agent holds, when there is something to say.
    pub fn journal_context(
        &self,
        run: &AgentRun,
        context: Option<ContextUse>,
    ) -> Result<(), EngineError> {
        match context {
            Some(context) => self.append(ExecutionEvent::AgentContext {
                step: run.step.clone(),
                agent: run.id.to_string(),
                context,
            }),
            None => Ok(()),
        }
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
    /// scheduler slot goes back, unfinished agents are marked failed. Those the human talks
    /// to go on. Returns the tasks told to stop.
    pub async fn shutdown_agents(&self) -> Vec<AbortHandle> {
        let mut stopped = Vec::new();
        let talking = self.talking();
        let entries: Vec<(AgentId, Arc<AgentSlot>)> = {
            let _guard = lock(&self.spawn_lock);
            lock(&self.agents)
                .values()
                .filter(|e| !talking.contains(&e.info.id))
                .map(|e| {
                    stopped.extend(e.team.shut_down());
                    (e.info.id.clone(), Arc::clone(&e.slot))
                })
                .collect()
        };
        for (id, slot) in entries {
            if self.is_in_talk(&id) {
                continue; // Since a moment ago.
            }
            slot.release().await;
            if let Some(entry) = lock(&self.agents).get_mut(&id)
                && entry.info.status.is_live()
            {
                entry.info.status = AgentStatus::Failed;
            }
        }
        stopped
    }
}
