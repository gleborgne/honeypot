//! Writing to an agent that has finished: it takes its conversation up again, answers, works
//! if it is asked to, and is finished again.
//!
//! What it does then changes neither the state of its step nor that of its run. The talk is
//! held by a [`Talk`]; see `ctx::talks`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use honeypot_config::resolve::{ResolvedAgent, ResolvedStep};
use honeypot_core::{
    Actor, ExecutionEvent, ExecutionId, ExecutionStatus, MessageDelivery, ProjectId, StepId,
};
use honeypot_harness::UserMessage;
use honeypot_store::TaskLayout;
use tokio::time::Instant;

use crate::error::EngineError;
use crate::journal::Journal;
use crate::mailbox::Mailbox;
use crate::messages::{self, Sending, SentMessage};
use crate::sync::lock;
use crate::tools::{AgentId, AgentStatus, Role};
use crate::turns::Outgoing;

use crate::execution::ctx::{ExecutionCtx, NewAgent, Scope, Talk};
use crate::execution::launch::journal_events;
use crate::execution::restart::{self, Saved};
use crate::execution::team::{Crew, Grant, Needs};
use crate::execution::{Engine, TaskSpec};

use super::opening::{Next, Opening};
use super::prompt::build_prompt;
use super::session::{hold_messages, play_sessions};
use super::steps::{PARENT_ENDED, step_crew, supervised_crew};
use super::{AgentRun, Attempt, Reminder, Trace};

/// How long a message waits for an agent that is starting or ending its session.
const BETWEEN_SESSIONS: Duration = Duration::from_secs(2);

/// What a message to an agent of an interrupted run needs ([`Engine::leave_message`]).
#[derive(Debug)]
pub enum Left {
    /// It is in the journal: resuming the run delivers it.
    ForResume(SentMessage),
    /// The agent was waiting for a message: resume the run, then send it.
    AfterResume,
    /// Resuming the run would not bring this agent back: continue it alone.
    Alone,
}

impl Engine {
    /// Sends a message from the human to `agent`, whether it works or has finished. A
    /// finished agent takes its conversation up again and answers; its run does not start
    /// again. The caller holds the gate of the task, as for [`Engine::resume_interrupted`].
    #[allow(clippy::too_many_arguments)]
    pub async fn continue_agent(
        &self,
        project: &ProjectId,
        execution: &ExecutionId,
        folder: &TaskLayout,
        task: TaskSpec,
        agent: &str,
        message: UserMessage,
        sending: impl Into<Sending>,
    ) -> Result<SentMessage, EngineError> {
        let sending = sending.into();
        let deadline = Instant::now() + BETWEEN_SESSIONS;
        loop {
            match self.send_message(execution, agent, message.clone(), sending.clone()) {
                Err(
                    EngineError::UnknownExecution(_)
                    | EngineError::UnknownAgent(_)
                    | EngineError::AgentNotRunning(_),
                ) => {}
                sent => return sent,
            }
            match self.place_of(execution, agent) {
                Whereabouts::Between => {}
                Whereabouts::Over => {
                    let engine = self.clone();
                    let (project, execution) = (project.clone(), execution.clone());
                    let (folder, task) = (folder.clone(), task.clone());
                    let (agent, message) = (agent.to_owned(), message.clone());
                    let id = sending.id.clone();
                    // It reads the journal and the folders of the run.
                    let sent = tokio::task::spawn_blocking(move || {
                        engine.open_talk(&project, &execution, &folder, task, &agent, message, id)
                    })
                    .await
                    .map_err(|e| EngineError::Invalid(e.to_string()))??;
                    if let Some(sent) = sent {
                        return Ok(sent);
                    }
                }
            }
            if Instant::now() > deadline {
                return Err(EngineError::AgentNotRunning(agent.to_owned()));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Leaves a message for an agent of an interrupted run that was at work: it reads it when
    /// the run is resumed. `id`: see [`Sending::id`].
    pub fn leave_message(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
        agent: &str,
        message: &UserMessage,
        id: Option<&str>,
    ) -> Result<Left, EngineError> {
        // Before the message is in the journal: without a folder, nobody would read it.
        self.restore_folders(execution, folder)?;
        let _guard = lock(&self.services.reopening);
        if self.services.execution(execution).is_some() {
            return Ok(Left::Alone);
        }
        let path = folder.run_events(execution);
        if !path.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let events = journal_events(&path)?;
        let journal = Journal::open(&path, execution.clone(), self.services.events.clone())?;
        let state = journal.state();
        if state.lifecycle != ExecutionStatus::Interrupted {
            return Ok(Left::Alone);
        }
        let resolved: honeypot_config::ResolvedOrchestration =
            serde_json::from_value(state.resolved_config.clone())?;
        let Some(saved) = crate::execution::launch::first_unfinished(&resolved, &state)
            .and_then(|step| resolved.root.steps.get(step))
            .and_then(|step| restart::find(&events, step))
            .and_then(|interrupted| interrupted.at_work(agent).cloned())
        else {
            return Ok(Left::Alone);
        };
        // Coming back, it finds again what the journal says it never read.
        let again = id.is_some_and(|id| state.sent.contains(id));
        if saved.status == AgentStatus::WaitingMessage && !again {
            return Ok(Left::AfterResume);
        }
        messages::validate(message, true)?;
        let id = id.map_or_else(messages::new_message_id, str::to_owned);
        let attachments =
            messages::store_attachments(&folder.run_attachments(execution), &id, &message.images)?;
        let event = ExecutionEvent::HumanMessage {
            step: saved.step.clone(),
            agent: agent.to_owned(),
            id: id.clone(),
            text: message.text.clone(),
            attachments: attachments.clone(),
            delivery: MessageDelivery::NextTurn,
            by: Actor::Human,
        };
        if !again {
            journal.append(event)?;
        }
        Ok(Left::ForResume(SentMessage {
            id,
            delivery: MessageDelivery::NextTurn,
            attachments,
        }))
    }

    fn place_of(&self, execution: &ExecutionId, agent: &str) -> Whereabouts {
        let Some(ctx) = self.services.execution(execution) else {
            return Whereabouts::Over;
        };
        let id = AgentId::from(agent);
        let status = ctx.with_agent(&id, |e| e.info.status);
        if ctx.is_in_talk(&id) {
            return Whereabouts::Between;
        }
        match status {
            Some(status) if status.is_live() => Whereabouts::Between,
            _ => Whereabouts::Over,
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// `None`: something else happens to the agent right now, try again.
    fn open_talk(
        &self,
        project: &ProjectId,
        execution: &ExecutionId,
        folder: &TaskLayout,
        task: TaskSpec,
        agent: &str,
        message: UserMessage,
        id: Option<String>,
    ) -> Result<Option<SentMessage>, EngineError> {
        let path = folder.run_events(execution);
        if !path.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        self.restore_folders(execution, folder)?;
        // Until the run is in memory. Not longer: the end of a talk may take it too.
        let guard = lock(&self.services.reopening);
        let agents = restart::fold(&journal_events(&path)?);
        let saved = agents
            .iter()
            .find(|s| s.id.as_str() == agent)
            .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?;
        let ctx = match self.services.execution(execution) {
            Some(ctx) => ctx,
            None => {
                let journal =
                    Journal::open(&path, execution.clone(), self.services.events.clone())?;
                let ctx = self.reopen(project, journal, execution, folder, task)?;
                Arc::new(ctx.without_driver())
            }
        };
        // The agent that created it has just given it more work: it reads the message there.
        let works = |e: &mut crate::execution::ctx::AgentEntry| e.info.status.is_live();
        if ctx.is_driven() && ctx.with_agent(&saved.id, works) == Some(true) {
            return Ok(None);
        }
        // Cut by a stop of the service, it never finished.
        let before = if saved.status.is_live() {
            AgentStatus::Failed
        } else {
            saved.status
        };
        // No answer to the gate is taken in between the two: it would be for code the agent
        // already changes.
        let hold = ctx.hold_gate();
        let Some(talk) = Talk::open(&ctx, &saved.id, before) else {
            return Ok(None);
        };
        drop(guard);
        // What the agent changes from now on is not the human's.
        ctx.suspend_gate(&hold)?;
        drop(hold);
        let (run, session) = revive(&ctx, &agents, saved)?;
        hold_messages(&ctx, &run);
        let sending = Sending { hold: false, id };
        let sent = ctx.send_human_message(agent, message, Actor::Human, sending)?;
        ctx.set_agent_status(&run.id, AgentStatus::Queued);
        let id = run.id.clone();
        let driver = Arc::clone(&ctx);
        let task = tokio::spawn(async move { answer(&driver, run, session, talk).await });
        ctx.talk_started(&id, task.abort_handle());
        Ok(Some(sent))
    }
}

/// Where an agent without a session is.
enum Whereabouts {
    /// It is about to start, or its session starts or ends.
    Between,
    Over,
}

/// The step `id` that runs agents, in `steps` or in the steps inside them, with its scope.
fn find_step<'a>(
    steps: &'a [ResolvedStep],
    scope: &Scope,
    id: &StepId,
) -> Option<(Scope, &'a ResolvedStep)> {
    steps.iter().find_map(|step| match step {
        ResolvedStep::Agent(_) | ResolvedStep::Supervised(_) => {
            (scope.step_id(step.id()) == *id).then(|| (scope.clone(), step))
        }
        ResolvedStep::Loop(inner) => find_step(&inner.steps, scope, id),
        ResolvedStep::Orchestration(inner) => {
            let child = scope.child(&inner.id, inner.scope.max_agents);
            find_step(&inner.scope.steps, &child, id)
        }
        ResolvedStep::HumanGate(_) | ResolvedStep::Action(_) => None,
    })
}

/// `agent` and the agents above it, itself first.
fn line_of<'a>(agents: &'a [Saved], agent: &'a Saved) -> Vec<&'a Saved> {
    let mut line = vec![agent];
    let mut current = agent;
    while let Some(parent) = current
        .parent
        .as_ref()
        .and_then(|p| agents.iter().find(|s| s.id == *p))
    {
        line.push(parent);
        current = parent;
    }
    line
}

/// Brings a finished agent back, with the session to go on with, if it is still good.
fn revive(
    ctx: &Arc<ExecutionCtx>,
    agents: &[Saved],
    saved: &Saved,
) -> Result<(AgentRun, Option<String>), EngineError> {
    let (scope, step) = find_step(&ctx.resolved.root.steps, &ctx.root_scope, &saved.step)
        .ok_or_else(|| EngineError::Invalid(format!("step {} no longer exists", saved.step)))?;
    let (first, mut crew, repo, inputs) = match step {
        ResolvedStep::Agent(s) => (
            &s.agent,
            step_crew(ctx, &scope),
            s.workdir.clone(),
            s.input.iter().map(str::to_owned).collect::<Vec<_>>(),
        ),
        ResolvedStep::Supervised(s) => (
            &s.supervisor,
            supervised_crew(s, &scope),
            None,
            s.input.iter().map(str::to_owned).collect(),
        ),
        _ => return Err(EngineError::AgentNotRunning(saved.id.to_string())),
    };

    // From the first agent of the step down to this one: what each may do.
    let line = line_of(agents, saved);
    if let (ResolvedStep::Supervised(s), Some(root)) = (step, line.last()) {
        // The plan went to the first supervisor of the step only (see `planned::is_over`).
        let mut leaders = agents.iter();
        let first = leaders.find(|a| a.step == saved.step && a.parent.is_none());
        crew.planned = !s.seats.is_empty() && first.is_some_and(|f| f.id == root.id);
    }
    let mut definitions: Vec<ResolvedAgent> = Vec::new();
    let mut above: Option<&Saved> = None;
    for member in line.iter().rev() {
        let definition = match (above, definitions.last()) {
            (Some(parent), Some(agent)) => {
                restart::child_definition(&crew, parent.role, agent, member)
            }
            _ => restart::running_as(first, member.running_as.as_deref().unwrap_or(&member.name))
                .ok_or_else(|| restart::no_profile(&member.name)),
        };
        definitions.push(definition.map_err(EngineError::Invalid)?);
        above = Some(member);
    }
    let agent = definitions
        .last()
        .cloned()
        .ok_or_else(|| EngineError::UnknownAgent(saved.id.to_string()))?;

    if ctx.with_agent(&saved.id, |_| ()).is_none()
        && let (Some(root), Some(definition)) = (line.last(), definitions.first())
    {
        bring_back(ctx, &scope, agents, root, definition, crew, repo)?;
    }
    // The rights of those above cap its own.
    for (member, definition) in line.iter().rev().zip(&definitions) {
        ctx.with_agent(&member.id, |e| {
            e.permissions = definition.permissions.clone();
            e.grant = Some(Grant::of(definition));
        });
    }

    // The worktree it had may be merged since: its session belongs to a folder that is gone.
    let (place, same_place) = match &saved.worktree {
        None => (ctx.run_place(), true),
        Some(name) => match ctx.named_place(name) {
            Ok(place) => (place, true),
            Err(_) => (ctx.run_place(), false),
        },
    };
    let workdir = place.workspace.dir_for(saved.repo.as_deref())?;
    if !workdir.is_dir() {
        return Err(EngineError::WorkspaceGone);
    }
    let _guard = lock(&ctx.spawn_lock);
    let (slot, team, crew, depth) = ctx
        .with_agent(&saved.id, |e| {
            e.place = place;
            e.workdir = workdir.clone();
            e.inbox = Arc::new(Mailbox::new(saved.id.to_string()));
            e.team.reopen();
            (
                Arc::clone(&e.slot),
                Arc::clone(&e.team),
                Arc::clone(&e.crew),
                e.depth,
            )
        })
        .ok_or_else(|| EngineError::UnknownAgent(saved.id.to_string()))?;
    let run = AgentRun {
        id: saved.id.clone(),
        slot,
        team,
        prompt: build_prompt(
            ctx,
            &scope,
            &agent,
            &inputs,
            &[],
            crew.open_at(depth),
            saved.prompt.as_deref(),
        ),
        agent,
        step: saved.step.clone(),
        role: saved.role,
        workdir,
        outputs: Vec::new(),
        reminder: Reminder::default(),
        restart: None,
        heard: AtomicBool::new(false),
        epilogue: true,
        trace: Trace::asked(ctx, 0),
    };
    let session = saved.session.clone().filter(|_| same_place);
    lock(&run.trace.account).clone_from(&saved.account);
    *lock(&run.trace.report) = saved.last_message.clone();
    Ok((run, session))
}

/// Registers again the agents of a step that is over. Nobody works.
fn bring_back(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    agents: &[Saved],
    root: &Saved,
    definition: &ResolvedAgent,
    crew: Crew,
    repo: Option<String>,
) -> Result<(), EngineError> {
    let over: Vec<Saved> = agents.iter().map(Saved::over).collect();
    let root = root.over();
    let crew = Arc::new(crew);
    let registered = ctx.register_agent(NewAgent {
        name: &root.name,
        step: &root.step,
        role: root.role,
        scope,
        place: ctx.run_place(),
        repo,
        parent: None,
        label: root.label.clone(),
        depth: 0,
        crew: Arc::clone(&crew),
        bounded_by: None,
        key: None,
        prompt: None,
        needs: Needs::default(),
        runs_on: Default::default(),
        saved: Some(&root),
    })?;
    restart::restore_team(
        ctx,
        scope,
        &over,
        &restart::Parent {
            saved: &root,
            team: &registered.team,
            crew: &crew,
            depth: 0,
            agent: definition,
        },
    );
    Ok(())
}

/// Plays the turns of a talk, until nobody has anything to say.
async fn answer(ctx: &Arc<ExecutionCtx>, run: AgentRun, mut session: Option<String>, talk: Talk) {
    let inbox = ctx.inbox_of(&run.id);
    let failure = loop {
        hold_messages(ctx, &run);
        run.heard.store(false, Ordering::SeqCst);
        let resumed = session.is_some();
        let outgoing = if resumed {
            Outgoing::default()
        } else {
            Outgoing::text(lost_conversation(&run))
        };
        let first = Next::Open(Opening {
            resume: session.take(),
            outgoing: outgoing.with(inbox.take_next()),
            last_message: None,
        });
        match play_sessions(ctx, &run, first, &inbox).await {
            Ok(Attempt::Completed(_)) => {
                if inbox.close_if_empty() {
                    break None;
                }
                // Written while its session ended.
                session = lock(&run.trace.session).clone();
            }
            // The harness does not find the session any more. The messages are back in the
            // mailbox.
            Ok(Attempt::Failed(reason)) if resumed && !run.heard.load(Ordering::SeqCst) => {
                tracing::warn!(agent = %run.id, reason, "cannot resume the session");
            }
            Ok(Attempt::Failed(reason)) => break Some(reason),
            Ok(Attempt::Quota(exhausted)) => {
                inbox.put_back(exhausted.humans);
                break Some(format!("quota exhausted on {}", exhausted.account.label()));
            }
            Err(e) => break Some(e.to_string()),
        }
    };
    if let Some(message) = failure
        && lock(&run.trace.error).as_ref() != Some(&message)
        && let Err(e) = ctx.append(ExecutionEvent::AgentError {
            step: run.step.clone(),
            agent: run.id.to_string(),
            message,
        })
    {
        tracing::warn!(agent = %run.id, error = %e, "journaling the failure of a talk");
    }
    ctx.stop_descendants(&run.id, PARENT_ENDED).await;
    // The gate that starts again looks at the code after the points of this agent.
    ctx.settle_point_marks().await;
    drop(talk);
    if let Err(e) = ctx.reopen_gate() {
        tracing::warn!(agent = %run.id, error = %e, "keeping the code of the gate that waits");
    }
}

/// What an agent reads when its conversation cannot be found.
fn lost_conversation(run: &AgentRun) -> String {
    let mut out = String::from(
        "## Your work is over\n\nYou finished this work earlier, and your conversation is \
         lost. The user now writes to you: answer them, and do only what they ask. Look at \
         the files to see what was done.\n",
    );
    if let Some(report) = lock(&run.trace.report).as_deref() {
        out.push_str(&format!("\nYour last message was:\n\n{report}\n"));
    }
    let who = match run.role {
        Role::Supervisor => "What you coordinated",
        Role::StepAgent | Role::SubAgent => "What you had been asked",
    };
    out.push_str(&format!("\n{who}:\n\n{}\n", run.prompt.trim_end()));
    out
}
