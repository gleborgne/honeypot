//! Going on in place after the service stopped in the middle of a step.
//!
//! The first agent of the step and the agents below it come back with the same ids, the
//! same parents and the same files. Those that had not finished resume their harness
//! session; the results of the others are still there to read. Nothing is rolled back.

use std::path::Path;
use std::sync::Arc;

use honeypot_config::resolve::{ResolvedAgent, ResolvedStep};
use honeypot_core::{
    Attachment, ContextUse, EventEnvelope, ExecutionEvent, HandBack, Progress, RunsOn,
    SessionSettings, StepId, TeamChoice, TeamEvent, projection,
};
use honeypot_harness::UserMessage;

use crate::accounts::key_of;
use crate::mailbox::InboxMessage;
use crate::messages::load_images;
use crate::scheduler::QuotaKey;
use crate::tools::{AgentId, AgentStatus, Role, SubAgentResult};
use crate::turns::Outgoing;
use crate::unread::Sent;

use super::StartedRun;
use super::agent::{AgentRun, run_sub_agent};
use super::ctx::{ExecutionCtx, NewAgent, Scope};
use super::planned;
use super::team::{Crew, Ending, Grant, Needs, Team, runs_on};

/// How an agent takes its work up again.
#[derive(Debug, Clone)]
pub(crate) struct Restart {
    /// Harness session to go on with. `None`: it is lost.
    pub session: Option<String>,
    /// Where its agents and its runs stand.
    pub facts: String,
    /// The account that session is kept under.
    pub account: Option<QuotaKey>,
    /// It was waiting for its agents: nothing to tell it before they finish.
    pub asleep: bool,
    /// The human had stopped its turn: it waits for their next message.
    pub waiting: bool,
    /// It had said or done something: it knows its instructions.
    pub heard: bool,
    /// What its harness, signed out or without credit, left without an answer.
    pub unanswered: Option<Outgoing>,
    /// Ids of the human messages it never read. They wait in its mailbox since it is registered,
    /// where the human can still change them.
    pub messages: Vec<String>,
    /// It had failed, for this reason, and what the human chose if they did (see `planned`).
    pub down: Option<(String, Option<TeamChoice>)>,
    /// The human puts it back to work: what it is told instead of the restart of the service.
    pub again: Option<String>,
}

/// One agent as the journal left it.
#[derive(Debug, Clone)]
pub(crate) struct Saved {
    pub id: AgentId,
    pub name: String,
    pub step: StepId,
    pub role: Role,
    pub repo: Option<String>,
    pub parent: Option<AgentId>,
    pub label: Option<String>,
    pub worktree: Option<String>,
    key: Option<String>,
    pub prompt: Option<String>,
    needs: Needs,
    runs_on: RunsOn,
    pub status: AgentStatus,
    /// Sequence number of the last change of `status`.
    status_seq: u64,
    pub progress: Option<Progress>,
    pub request: Option<String>,
    /// Definition its last session ran: its own, or a quota fallback.
    pub running_as: Option<String>,
    pub session: Option<String>,
    /// The account of its last session.
    pub account: Option<QuotaKey>,
    pub last_message: Option<String>,
    last_error: Option<String>,
    heard: bool,
    pub settings: SessionSettings,
    pub context: ContextUse,
    unanswered: Option<(String, Vec<Attachment>)>,
    sent: Sent,
    down: Option<(String, Option<TeamChoice>)>,
    /// It had failed for this reason, the human puts it back to work, and it has not begun yet.
    again: Option<String>,
    hand_back: Option<HandBack>,
}

/// The step that was cut, with its agents.
#[derive(Debug)]
pub(crate) struct Interrupted {
    pub step: StepId,
    pub root: Saved,
    agents: Vec<Saved>,
}

impl Interrupted {
    /// The agent `id`, when resuming the step brings it back to work: neither it nor those
    /// above it had finished.
    pub fn at_work(&self, id: &str) -> Option<&Saved> {
        let agent = self.agents.iter().find(|s| s.id.as_str() == id)?;
        let mut current = agent;
        while current.status.is_live() {
            if current.id == self.root.id {
                return Some(agent);
            }
            let parent = current.parent.as_ref()?;
            current = self.agents.iter().find(|s| s.id == *parent)?;
        }
        None
    }
}

impl Saved {
    /// The human messages that wait for it, when it goes on: with their images from `dir`.
    pub fn unread(&self, dir: &Path) -> Vec<InboxMessage> {
        match self.status.is_live() {
            true => self.sent.unread(dir),
            false => Vec::new(),
        }
    }

    /// The same agent, which does not work: whatever it was doing was cut.
    pub fn over(&self) -> Self {
        let mut saved = self.clone();
        if saved.status.is_live() {
            saved.status = AgentStatus::Failed;
        }
        saved
    }
}

pub(crate) fn fold(events: &[EventEnvelope<ExecutionEvent>]) -> Vec<Saved> {
    let mut out: Vec<Saved> = Vec::new();
    let find = |out: &mut Vec<Saved>, id: &str, f: &mut dyn FnMut(&mut Saved)| {
        if let Some(saved) = out.iter_mut().find(|s| s.id.as_str() == id) {
            f(saved);
        }
    };
    for env in events {
        match &env.event {
            ExecutionEvent::AgentRegistered {
                step,
                agent,
                name,
                role,
                repo,
                parent,
                label,
                worktree,
                key,
                prompt,
                optional,
                early_result,
                runs_on,
            } => {
                out.retain(|s| s.id.as_str() != agent);
                out.push(Saved {
                    id: AgentId::from(agent.as_str()),
                    name: name.clone(),
                    step: step.clone(),
                    role: *role,
                    repo: repo.clone(),
                    parent: parent.as_deref().map(AgentId::from),
                    label: label.clone(),
                    worktree: worktree.clone(),
                    key: key.clone(),
                    prompt: prompt.clone(),
                    needs: Needs {
                        optional: *optional,
                        early: *early_result,
                    },
                    runs_on: runs_on.clone(),
                    status: AgentStatus::Queued,
                    status_seq: env.seq,
                    progress: None,
                    request: None,
                    running_as: None,
                    session: None,
                    account: None,
                    last_message: None,
                    last_error: None,
                    heard: false,
                    settings: projection::agent_settings(events, agent),
                    context: projection::agent_context(events, agent),
                    unanswered: projection::unanswered(events, agent),
                    sent: Sent::of(events, agent),
                    down: None,
                    again: None,
                    hand_back: None,
                });
            }
            ExecutionEvent::AgentStatusChanged { agent, status, .. } => {
                find(&mut out, agent, &mut |s| {
                    // Said again after a restart: it did not change then.
                    if s.status != *status {
                        s.status = *status;
                        s.status_seq = env.seq;
                    }
                });
            }
            ExecutionEvent::AgentProgress {
                agent,
                progress,
                label,
                ..
            } => find(&mut out, agent, &mut |s| {
                s.progress = Some(progress.clone());
                if label.is_some() {
                    s.label.clone_from(label);
                }
            }),
            ExecutionEvent::AgentRenamed { agent, label, .. } => {
                find(&mut out, agent, &mut |s| s.label = Some(label.clone()));
            }
            ExecutionEvent::AgentPlanReset { agent, message, .. } => {
                find(&mut out, agent, &mut |s| {
                    s.progress = None;
                    s.request = Some(message.clone());
                });
            }
            ExecutionEvent::AgentPlanFinished { agent, .. } => find(&mut out, agent, &mut |s| {
                if let Some(progress) = s.progress.as_mut() {
                    progress.finish();
                }
            }),
            ExecutionEvent::AgentSessionStarted {
                agent,
                name,
                harness,
                account,
                handover,
                ..
            } => {
                find(&mut out, agent, &mut |s| {
                    s.again = None;
                    // The session of another harness means nothing to this one, and one that
                    // did not follow to this account is lost.
                    if s.running_as.as_ref() != Some(name) || *handover {
                        s.session = None;
                        s.running_as = Some(name.clone());
                    }
                    s.account = Some(key_of(*harness, account.as_ref()));
                });
            }
            ExecutionEvent::HarnessSessionId {
                agent, session_id, ..
            } => find(&mut out, agent, &mut |s| {
                s.session = Some(session_id.clone());
            }),
            ExecutionEvent::AgentMessage { agent, text, .. } => {
                find(&mut out, agent, &mut |s| {
                    s.last_message = Some(text.clone());
                    s.heard = true;
                });
            }
            ExecutionEvent::ToolCall { agent, .. }
            | ExecutionEvent::AgentTurnCompleted { agent, .. } => {
                find(&mut out, agent, &mut |s| s.heard = true);
            }
            ExecutionEvent::AgentError { agent, message, .. } => {
                find(&mut out, agent, &mut |s| {
                    s.last_error = Some(message.clone())
                });
            }
            ExecutionEvent::Team(TeamEvent::Down { agent, reason }) => {
                find(&mut out, agent, &mut |s| {
                    s.again = None;
                    s.down = Some((reason.clone(), None));
                });
            }
            ExecutionEvent::Team(TeamEvent::Chosen { agent, choice }) => {
                find(&mut out, agent, &mut |s| match (choice, &mut s.down) {
                    (TeamChoice::Restart, down) => {
                        s.again = down.take().map(|(reason, _)| reason);
                        // Its status still says that it waits for the human.
                        s.status = AgentStatus::Queued;
                        s.status_seq = env.seq;
                    }
                    (choice, Some((_, chosen))) => *chosen = Some(*choice),
                    _ => {}
                });
            }
            ExecutionEvent::Team(TeamEvent::HandedBack { agent, hand_back }) => {
                find(&mut out, agent, &mut |s| {
                    s.hand_back = Some(hand_back.clone())
                });
            }
            _ => {}
        }
    }
    out
}

/// What was running in `step` when the service stopped, when its agents can go on: the first
/// one had not finished, and its session is known. One the human stopped before its session
/// was known goes on too: it must not start again by itself.
pub(crate) fn find(
    events: &[EventEnvelope<ExecutionEvent>],
    step: &ResolvedStep,
) -> Option<Interrupted> {
    if !matches!(step, ResolvedStep::Agent(_) | ResolvedStep::Supervised(_)) {
        return None;
    }
    let agents = fold(events);
    let root = agents
        .iter()
        .rev()
        .find(|s| s.step.as_str() == step.id() && s.parent.is_none())
        .filter(|s| {
            // Without a session but with agents: they were created for it before it began. The
            // team of a plan may be cut before its first agent.
            s.status.is_live()
                && (s.session.is_some()
                    || s.status == AgentStatus::WaitingMessage
                    || s.down.is_some()
                    || s.again.is_some()
                    || matches!(step, ResolvedStep::Supervised(step) if !step.seats.is_empty())
                    || agents.iter().any(|a| a.parent.as_ref() == Some(&s.id)))
        })?
        .clone();
    Some(Interrupted {
        step: root.step.clone(),
        root,
        agents,
    })
}

/// `agent`, or the fallback of it named `name`.
pub(crate) fn running_as(agent: &ResolvedAgent, name: &str) -> Option<ResolvedAgent> {
    let mut next = Some(agent);
    while let Some(candidate) = next {
        if candidate.name == name {
            return Some(candidate.clone());
        }
        next = candidate.fallback.as_deref();
    }
    None
}

pub(crate) fn no_profile(name: &str) -> String {
    format!("profile {name:?} no longer exists")
}

/// Whether the agents of a parent with this role keep their own rights.
fn keeps_rights(crew: &Crew, parent: Role) -> bool {
    crew.recipe && parent == Role::Supervisor
}

/// The definition `saved` last ran, within the rights of its parent, which runs `parent`.
pub(crate) fn child_definition(
    crew: &Crew,
    parent_role: Role,
    parent: &ResolvedAgent,
    saved: &Saved,
) -> Result<ResolvedAgent, String> {
    definition_within(crew, parent_role, &Grant::of(parent), saved)
}

/// The same, from what the parent hands down.
pub(crate) fn definition_within(
    crew: &Crew,
    parent_role: Role,
    grant: &Grant,
    saved: &Saved,
) -> Result<ResolvedAgent, String> {
    let mut agent = crew
        .allowed
        .iter()
        .find(|a| a.name == saved.name)
        .cloned()
        .ok_or_else(|| no_profile(&saved.name))?;
    runs_on::apply(&saved.runs_on, &mut agent, crew, Some(grant))?;
    if !keeps_rights(crew, parent_role) {
        grant.restrict(&mut agent);
    }
    match &saved.running_as {
        Some(name) => running_as(&agent, name).ok_or_else(|| no_profile(name)),
        None => Ok(agent),
    }
}

/// Where the runs that agents started stand after a restart. `None` when there are none.
pub(crate) fn runs_note<'a>(runs: impl Iterator<Item = &'a StartedRun>) -> Option<String> {
    let runs: Vec<&serde_json::Value> = runs.map(|r| &r.run).collect();
    if runs.is_empty() {
        return None;
    }
    let json = serde_json::to_string_pretty(&runs).ok()?;
    Some(format!(
        "## Runs after the restart\n\nThe service restarted while you were working. Here are \
         the runs you had started. Call `start_run` again with the same `key` to get back the \
         result of one that succeeded, or to go on with one that was interrupted: nothing is \
         done twice.\n\n```json\n{json}\n```\n"
    ))
}

/// An agent whose children come back.
pub(crate) struct Parent<'a> {
    pub saved: &'a Saved,
    pub team: &'a Arc<Team>,
    pub crew: &'a Arc<Crew>,
    pub depth: u32,
    /// Its definition, as it runs now.
    pub agent: &'a ResolvedAgent,
}

/// Puts the first agent of the step back to work, with every agent below it.
pub(crate) fn go_on(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    run: &mut AgentRun,
    crew: &Arc<Crew>,
    interrupted: &Interrupted,
) {
    let root = &interrupted.root;
    let mut known = true;
    match running_as(&run.agent, root.running_as.as_deref().unwrap_or(&root.name)) {
        Some(agent) => run.agent = agent,
        None => known = false,
    }
    let agents = restore_team(
        ctx,
        scope,
        &interrupted.agents,
        &Parent {
            saved: root,
            team: &run.team,
            crew,
            depth: 0,
            agent: &run.agent,
        },
    );
    let mut restart = restart_of(ctx, root, &agents);
    if !known {
        restart.session = None;
        restart.asleep = false;
        restart.waiting = false;
    }
    run.restart = Some(restart);
}

fn restart_of(ctx: &ExecutionCtx, saved: &Saved, agents: &str) -> Restart {
    let runs = runs_note(
        ctx.task
            .started_runs
            .iter()
            .filter(|r| r.agent == saved.id.as_str()),
    );
    let mut facts = String::new();
    if !agents.is_empty() {
        facts.push_str(&format!("\nYour agents:\n\n{agents}"));
    }
    if let Some(runs) = &runs {
        facts.push_str(&format!("\n{runs}"));
    }
    let dir = ctx.folder.run_attachments(&ctx.id);
    let unread = saved.sent.unread(&dir);
    Restart {
        // As without a restart of the service: what it never read is lost.
        session: (saved.session.clone()).filter(|_| saved.again.is_none() || saved.heard),
        account: saved.account.clone(),
        facts,
        // The runs it waited for stopped: it has to start them again.
        asleep: saved.status == AgentStatus::Asleep && saved.session.is_some() && runs.is_none(),
        waiting: saved.status == AgentStatus::WaitingMessage && saved.down.is_none(),
        heard: saved.heard,
        unanswered: saved
            .unanswered
            .as_ref()
            .map(|(text, attachments)| Outgoing {
                text: Some(UserMessage {
                    text: text.clone(),
                    images: load_images(&dir, attachments),
                }),
                attachments: attachments.clone(),
                humans: Vec::new(),
            }),
        messages: unread.into_iter().map(|m| m.id).collect(),
        down: saved.down.clone(),
        again: saved.again.as_deref().map(planned::asked_to_go_on),
    }
}

/// Brings back the agents `parent` had created. Returns where each one stands, in words.
pub(crate) fn restore_team(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    agents: &[Saved],
    parent: &Parent<'_>,
) -> String {
    let mut lines = String::new();
    for saved in agents
        .iter()
        .filter(|s| s.parent.as_ref() == Some(&parent.saved.id))
    {
        match restore_child(ctx, scope, agents, parent, saved) {
            Ok(state) => {
                let label = saved.label.as_ref().map(|l| format!(" ({l})"));
                lines.push_str(&format!(
                    "- {}{}: {state}\n",
                    saved.id,
                    label.unwrap_or_default()
                ));
            }
            Err(e) => tracing::warn!(agent = %saved.id, error = %e, "cannot bring an agent back"),
        }
    }
    lines
}

fn restore_child(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    agents: &[Saved],
    parent: &Parent<'_>,
    saved: &Saved,
) -> Result<&'static str, crate::error::EngineError> {
    let free = keeps_rights(parent.crew, parent.saved.role);
    // What it needs to work again.
    let ready = || -> Result<_, String> {
        if !parent.saved.status.is_live() {
            return Err("stopped: the agent that created it is over".to_owned());
        }
        let agent = child_definition(parent.crew, parent.saved.role, parent.agent, saved)?;
        let place = match &saved.worktree {
            Some(name) => ctx.named_place(name).map_err(|e| e.to_string())?,
            None => ctx.run_place(),
        };
        let prompt = saved
            .prompt
            .clone()
            .ok_or_else(|| "its instructions are not in the journal".to_owned())?;
        Ok((agent, place, prompt))
    };
    let ready = saved.status.is_live().then(ready);
    let place = match &ready {
        Some(Ok((_, place, _))) => place.clone(),
        _ => ctx.run_place(),
    };
    let depth = parent.depth + 1;
    let registered = ctx.register_agent(NewAgent {
        name: &saved.name,
        step: &saved.step,
        role: saved.role,
        scope,
        place,
        repo: saved.repo.clone(),
        parent: Some(parent.saved.id.clone()),
        label: saved.label.clone(),
        depth,
        crew: Arc::clone(parent.crew),
        bounded_by: (!free).then(|| parent.saved.id.clone()),
        key: saved.key.clone(),
        prompt: None,
        needs: saved.needs,
        runs_on: saved.runs_on.clone(),
        saved: Some(saved),
    })?;

    let ending = Arc::new(Ending::new());
    let over = |result: SubAgentResult| {
        ending.claim();
        ending.publish(result);
        tokio::spawn(async {}).abort_handle()
    };
    // Its own agents first: it sleeps or not depending on them.
    let definition = match &ready {
        Some(Ok((agent, _, _))) => agent.clone(),
        _ => parent.agent.clone(),
    };
    let own_status = match &ready {
        Some(Ok(_)) => saved.status,
        Some(Err(_)) => AgentStatus::Failed,
        None => saved.status,
    };
    let as_parent = Saved {
        status: own_status,
        ..saved.clone()
    };
    let below = restore_team(
        ctx,
        scope,
        agents,
        &Parent {
            saved: &as_parent,
            team: &registered.team,
            crew: parent.crew,
            depth,
            agent: &definition,
        },
    );
    let (task, told, state) = match ready {
        None => {
            let succeeded = saved.status == AgentStatus::Succeeded;
            let result = SubAgentResult {
                agent: saved.id.clone(),
                name: saved.name.clone(),
                succeeded,
                message: saved.last_message.clone().filter(|_| succeeded),
                hand_back: saved.hand_back.clone().filter(|_| succeeded),
                error: (!succeeded).then(|| match &saved.down {
                    Some((reason, Some(choice))) => planned::told(reason, *choice),
                    _ => (saved.last_error.clone())
                        .unwrap_or_else(|| "it failed or was stopped".to_owned()),
                }),
            };
            // A sleeping parent has not read what ended since.
            let told = !(parent.saved.status == AgentStatus::Asleep
                && saved.status_seq > parent.saved.status_seq);
            let state = if succeeded {
                "finished; `read_result` gives its report"
            } else {
                "failed; `read_result` says why"
            };
            (over(result), told, state)
        }
        Some(Err(reason)) => {
            ctx.set_agent_status(&saved.id, AgentStatus::Failed);
            let error = format!("it could not go on after the service restarted: {reason}");
            let result = SubAgentResult::failed(saved.id.clone(), saved.name.clone(), error);
            (
                over(result),
                false,
                "could not go on; `read_result` says why",
            )
        }
        Some(Ok((agent, _, prompt))) => {
            // Never started: nothing to go on with, it simply starts. Unless it could not, and
            // the human decides.
            let known = saved.running_as.is_some() || saved.down.is_some() || saved.again.is_some();
            let restart = known.then(|| restart_of(ctx, saved, &below));
            let task = run_sub_agent(
                Arc::clone(ctx),
                registered,
                agent,
                scope,
                saved.step.clone(),
                &prompt,
                Arc::clone(&ending),
                Arc::clone(parent.team),
                restart,
            );
            (task, false, "goes on with its work")
        }
    };
    parent.team.add(
        saved.id.clone(),
        saved.key.clone(),
        ending,
        task,
        told,
        saved.needs,
    );
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::EventPayload;

    /// What its parent chose is in the journal: the agent comes back on the same harness.
    #[test]
    fn an_agent_on_another_harness_stays_there_after_a_restart() {
        let profile: ResolvedAgent = serde_json::from_value(serde_json::json!({
            "name": "dev", "harness": "claude", "model": "opus", "effort": null,
            "instructions": null, "skills": [], "permissions": {}, "mcp_servers": [],
            "fallback": null,
        }))
        .unwrap();
        let events: Vec<EventEnvelope<ExecutionEvent>> = [serde_json::json!({
            "type": "agent_registered", "step": "work", "agent": "dev-2", "name": "dev",
            "role": "sub_agent", "parent": "dev-1",
            "runs_on": { "harness": "codex", "model": "gpt-6" },
        })]
        .into_iter()
        .zip(1..)
        .map(|(event, seq)| EventEnvelope {
            v: ExecutionEvent::SCHEMA_VERSION,
            seq,
            ts: jiff::Timestamp::UNIX_EPOCH,
            event: serde_json::from_value(event).unwrap(),
        })
        .collect();
        let crew = Crew {
            allowed: vec![profile.clone()],
            ..Crew::default()
        };
        let saved = fold(&events).remove(0);
        let agent = child_definition(&crew, Role::StepAgent, &profile, &saved).unwrap();
        assert_eq!(agent.harness, honeypot_core::HarnessKind::Codex);
        assert_eq!(agent.model.as_deref(), Some("gpt-6"));
    }

    /// A parent that sleeps, and what ends meanwhile: its status is journaled again at each
    /// restart, and what it has not read stays unread.
    #[test]
    fn a_status_said_again_after_a_restart_is_not_a_change() {
        let registered = |agent: &str, parent: Option<&str>| ExecutionEvent::AgentRegistered {
            step: "work".into(),
            agent: agent.into(),
            name: "dev".into(),
            role: Role::StepAgent,
            repo: None,
            parent: parent.map(str::to_owned),
            label: None,
            worktree: None,
            key: None,
            prompt: None,
            optional: false,
            early_result: false,
            runs_on: Default::default(),
        };
        let status = |agent: &str, status| ExecutionEvent::AgentStatusChanged {
            step: "work".into(),
            agent: agent.into(),
            status,
        };
        let events: Vec<_> = [
            registered("dev-1", None),
            registered("dev-2", Some("dev-1")),
            status("dev-1", AgentStatus::Asleep),
            status("dev-2", AgentStatus::Succeeded),
            status("dev-1", AgentStatus::Asleep),
        ]
        .into_iter()
        .zip(1..)
        .map(|(event, seq)| EventEnvelope {
            v: ExecutionEvent::SCHEMA_VERSION,
            seq,
            ts: jiff::Timestamp::UNIX_EPOCH,
            event,
        })
        .collect();
        let saved = fold(&events);
        assert!(saved[1].status_seq > saved[0].status_seq);
    }
}
