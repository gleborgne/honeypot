//! Agent sessions: the `agent` and `supervised` steps, sub-agents, and the quota
//! fallback.

mod afterword;
mod commands;
pub(super) use commands::definition_of;
mod idle;
mod opening;
mod outputs;
mod prompt;
mod session;
mod setup;
mod silence;
mod steps;
mod toolset;
mod turn;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{ExecutionEvent, ExecutionStatus, StepId};

use crate::error::EngineError;
use crate::mailbox::Mailbox;
use crate::scheduler::QuotaKey;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{AgentId, Role};

use super::ctx::ExecutionCtx;
use super::restart::Restart;
use super::team::Team;

pub use afterword::Left;
pub(crate) use setup::{TokenGuard, skill_sources};
pub(crate) use steps::{agent_step, run_sub_agent, supervised_step};
pub(crate) use turn::{STOP_TURN_LIMIT, until};

use session::attempt;

/// One agent run: a session that plays its first turn, then one more each time it is woken
/// up.
pub(crate) struct AgentRun {
    pub id: AgentId,
    pub slot: Arc<AgentSlot>,
    pub team: Arc<Team>,
    pub agent: ResolvedAgent,
    pub step: StepId,
    pub role: Role,
    pub workdir: PathBuf,
    pub prompt: String,
    /// Artifacts the step expects.
    pub outputs: Vec<String>,
    pub reminder: Reminder,
    /// It goes on after a restart of the service (taken by its first session).
    pub restart: Option<Restart>,
    /// It said or did something since this service runs it.
    pub heard: AtomicBool,
    /// Its work was over before: it only answers the human (see `afterword`).
    pub epilogue: bool,
    pub trace: Trace,
}

/// What its sessions leave behind them.
#[derive(Debug, Default)]
pub(crate) struct Trace {
    /// The last known session.
    session: Mutex<Option<String>>,
    /// The last error in the journal.
    error: Mutex<Option<String>>,
    /// Its last message before a talk.
    report: Mutex<Option<String>>,
}

/// The one reminder an agent gets when it stops before the end of its work.
#[derive(Debug, Default)]
pub(crate) struct Reminder(Mutex<Option<Option<String>>>);

impl Reminder {
    fn is_sent(&self) -> bool {
        lock(&self.0).is_some()
    }

    /// `report`: the last message of the agent, before the reminder.
    fn sent(&self, report: Option<String>) {
        *lock(&self.0) = Some(report);
    }

    /// The work was over before the reminder: whatever happens after it only adds to the
    /// report.
    fn settle(&self, attempt: Attempt) -> Attempt {
        let Some(report) = lock(&self.0).take() else {
            return attempt;
        };
        let after = match attempt {
            Attempt::Completed(message) => message,
            Attempt::Failed(_) | Attempt::Quota => None,
        };
        let parts: Vec<String> = report.into_iter().chain(after).collect();
        Attempt::Completed((!parts.is_empty()).then(|| parts.join("\n\n")))
    }
}

pub(crate) enum AgentOutcome {
    /// The turn completed; last complete message of the agent.
    Completed(Option<String>),
    Failed(String),
}

enum Attempt {
    Completed(Option<String>),
    Failed(String),
    Quota,
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::StepAgent => "step_agent",
        Role::Supervisor => "supervisor",
        Role::SubAgent => "sub_agent",
    }
}

pub(crate) fn effort_name(agent: &ResolvedAgent) -> Option<String> {
    agent.effort.clone().map(String::from)
}

/// Refuses the messages written once the agent is over, however it ends.
struct Closing(Arc<Mailbox>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Runs the agent to its end (see [`play`]), then says which messages it never read.
pub(crate) async fn run_with_fallback(
    ctx: &Arc<ExecutionCtx>,
    run: &mut AgentRun,
    restore: Option<&StepId>,
) -> Result<AgentOutcome, EngineError> {
    let inbox = Closing(ctx.inbox_of(&run.id));
    let outcome = play(ctx, run, &inbox.0, restore).await;
    for late in inbox.0.close() {
        ctx.append(ExecutionEvent::AgentError {
            step: run.step.clone(),
            agent: run.id.to_string(),
            message: format!(
                "message {} was not delivered: the agent finished its turn",
                late.id
            ),
        })?;
    }
    outcome
}

/// Runs the agent until its turn completes or fails. On an exhausted quota, the
/// fallback agent takes over (from the step checkpoint `restore`, if any); with
/// no fallback, the execution pauses until the quota comes back.
async fn play(
    ctx: &Arc<ExecutionCtx>,
    run: &mut AgentRun,
    inbox: &Mailbox,
    restore: Option<&StepId>,
) -> Result<AgentOutcome, EngineError> {
    let mut restart = run.restart.take();
    loop {
        let resumed = restart.clone().filter(|r| r.session.is_some());
        match attempt(ctx, run, inbox, restart.take()).await? {
            Attempt::Completed(message) => return Ok(AgentOutcome::Completed(message)),
            Attempt::Failed(reason) => match resumed {
                // The harness does not find the session any more: start the work again,
                // knowing that a part of it is done.
                Some(lost) if !run.heard.load(Ordering::SeqCst) => {
                    tracing::warn!(agent = %run.id, reason, "cannot resume the session");
                    restart = Some(Restart {
                        session: None,
                        asleep: false,
                        waiting: false,
                        // They are back in the mailbox.
                        messages: Vec::new(),
                        ..lost
                    });
                    continue;
                }
                _ => return Ok(AgentOutcome::Failed(reason)),
            },
            // The next attempt reads what the human writes during the pause.
            Attempt::Quota => session::hold_messages(ctx, run),
        }
        let kind = run.agent.harness;
        ctx.services.quota.pause(kind);
        match run.agent.fallback.as_deref().cloned() {
            Some(fallback) => {
                // Same harness: keep scheduling it (the fallback may use another model).
                if fallback.harness != kind {
                    ctx.services.scheduler.pause_quota(QuotaKey::harness(kind));
                }
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore(step)?;
                }
                ctx.set_step(
                    &run.step,
                    honeypot_core::StepState::Running,
                    Some(format!(
                        "quota exhausted on {kind}: fallback to agent {}",
                        fallback.name
                    )),
                )?;
                ctx.with_agent(&run.id, |e| e.info.name = fallback.name.clone());
                ctx.forget_model(run)?;
                run.agent = fallback;
            }
            None => {
                ctx.services.scheduler.pause_quota(QuotaKey::harness(kind));
                ctx.set_status(
                    ExecutionStatus::PausedQuota,
                    Some(format!("quota exhausted on {kind}")),
                )?;
                ctx.services.quota.wait_restored(kind).await;
                ctx.set_status(ctx.active_status(), None)?;
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore(step)?;
                }
            }
        }
    }
}
