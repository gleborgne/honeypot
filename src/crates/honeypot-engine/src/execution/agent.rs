//! Agent sessions: the `agent` and `supervised` steps, sub-agents, and the quota
//! fallback.

mod afterword;
mod commands;
pub(super) use commands::definition_of;
mod idle;
mod opening;
mod outputs;
mod prompt;
mod reminders;
mod session;
mod setup;
mod silence;
mod steps;
mod suggestion;
mod toolset;
mod traced;
mod turn;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{
    ExecutionEvent, ExecutionStatus, HarnessKind, HumanAnswer, SessionControls, StepId,
};
use honeypot_trace::Cause;

use crate::accounts::Working;
use crate::error::EngineError;
use crate::mailbox::{InboxMessage, Mailbox};
use crate::mcp::answer_text;
use crate::scheduler::QuotaKey;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{AgentId, Role};

use super::ctx::ExecutionCtx;
use super::restart::Restart;
use super::team::Team;

pub use afterword::Left;
pub(crate) use outputs::adopt_bare;
pub(crate) use setup::{TokenGuard, skill_sources};
pub(crate) use steps::{PARENT_ENDED, agent_step, run_sub_agent, supervised_step};
pub(crate) use turn::{STOP_TURN_LIMIT, until};

use opening::Opening;
use session::{Start, attempt};

/// Access controls for a run agent. Codex chats use the connector's ordinary controls.
pub(super) fn controls(
    mut controls: SessionControls,
    agent: &ResolvedAgent,
    read_only: bool,
) -> SessionControls {
    if manages_codex_access(agent, read_only) {
        controls.access_mode = true;
    }
    controls
}

fn manages_codex_access(agent: &ResolvedAgent, read_only: bool) -> bool {
    agent.harness == HarnessKind::Codex
        && !read_only
        && !agent.tools.allow.as_ref().is_some_and(Vec::is_empty)
}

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
    /// The account that session is kept under.
    account: Mutex<Option<QuotaKey>>,
    /// The last error in the journal.
    error: Mutex<Option<String>>,
    /// Its last message before a talk.
    report: Mutex<Option<String>>,
    /// The performance traces are on: what follows is for them alone.
    traced: bool,
    /// Why its next turn starts.
    causes: Mutex<BTreeSet<Cause>>,
    /// How long what its parent asked for, or the human of the previous attempt, is, in bytes.
    asked_bytes: usize,
    /// How long it waited for the slot of its next session.
    queued: Mutex<Duration>,
    /// How long the answers of the human its next turn starts with are, in bytes.
    answered: Mutex<usize>,
}

impl Trace {
    pub fn asked(ctx: &ExecutionCtx, asked_bytes: usize) -> Self {
        Self {
            traced: ctx.services.tracer.is_on(),
            asked_bytes,
            ..Self::default()
        }
    }

    fn because(&self, cause: Cause) {
        if self.traced {
            lock(&self.causes).insert(cause);
        }
    }

    /// Its next turn starts with them.
    fn answered(&self, answers: &[(String, HumanAnswer)]) {
        if !self.traced {
            return;
        }
        self.because(Cause::Answer);
        let bytes: usize = answers.iter().map(|(_, a)| answer_text(a).len()).sum();
        *lock(&self.answered) += bytes;
    }

    pub fn last_session(&self) -> (Option<String>, Option<QuotaKey>) {
        (lock(&self.session).clone(), lock(&self.account).clone())
    }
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
            Attempt::Failed(_) | Attempt::Quota(_) => None,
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
    Quota(Box<Exhausted>),
}

/// Nothing is left of the account of the agent, and no other one takes over by itself.
struct Exhausted {
    account: Working,
    /// To go on with under another account.
    opening: Opening,
    /// The human messages of the cut turn, for an agent that starts the work again.
    humans: Vec<InboxMessage>,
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
/// no fallback, the execution pauses until the quota comes back, or until the run goes on
/// under another account.
async fn play(
    ctx: &Arc<ExecutionCtx>,
    run: &mut AgentRun,
    inbox: &Mailbox,
    restore: Option<&StepId>,
) -> Result<AgentOutcome, EngineError> {
    let mut start = run.restart.take().map_or(Start::Fresh, |restart| {
        lock(&run.trace.account).clone_from(&restart.account);
        Start::Again(restart)
    });
    loop {
        let resumed = match &start {
            Start::Again(restart) if restart.session.is_some() => Some(restart.clone()),
            _ => None,
        };
        let exhausted = match attempt(ctx, run, inbox, start).await? {
            Attempt::Completed(message) => return Ok(AgentOutcome::Completed(message)),
            Attempt::Failed(reason) => match resumed {
                // The harness does not find the session any more: start the work again,
                // knowing that a part of it is done.
                Some(lost) if !run.heard.load(Ordering::SeqCst) => {
                    tracing::warn!(agent = %run.id, reason, "cannot resume the session");
                    start = Start::Again(Restart {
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
            Attempt::Quota(exhausted) => *exhausted,
        };
        // The next attempt reads what the human writes during the pause.
        session::hold_messages(ctx, run);
        let Exhausted {
            account,
            opening,
            humans,
        } = exhausted;
        let kind = run.agent.harness;
        if ctx.resolved.read_only {
            // A review does not wait for hours: the human asks for it again when they want.
            return Ok(AgentOutcome::Failed(format!(
                "nothing is left of {}",
                account.label()
            )));
        }
        let scheduler = &ctx.services.scheduler;
        match run.agent.fallback.as_deref().cloned() {
            Some(fallback) => {
                // Same harness: keep scheduling it (the fallback may use another model).
                if fallback.harness != kind {
                    scheduler.pause_quota(account.key);
                }
                inbox.put_back(humans);
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore_settled(step).await?;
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
                start = Start::Fresh;
            }
            None => {
                scheduler.pause_quota(account.key.clone());
                ctx.with_agent(&run.id, |e| e.out_of_credit = true);
                ctx.set_status(
                    ExecutionStatus::PausedQuota,
                    Some(format!("quota exhausted on {}", account.label())),
                )?;
                let switched = ctx.wait_credit(&account.key).await;
                ctx.with_agent(&run.id, |e| e.out_of_credit = false);
                ctx.set_status(ctx.active_status(), None)?;
                if switched {
                    start = Start::GoOn(opening);
                    continue;
                }
                inbox.put_back(humans);
                start = Start::Fresh;
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore_settled(step).await?;
                }
            }
        }
    }
}
