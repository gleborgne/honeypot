//! More work for an agent that has finished, asked by the agent that created it: it takes its
//! conversation up again, and its creator gets its new result like the first one.
//!
//! It is the same agent (same id, session, files and rights), not a new one: what it learned is
//! not paid for twice.

use std::sync::Arc;

use honeypot_core::{AccessMode, AgentMailSent, ExecutionEvent, HandBack, MailOutcome, TeamEvent};

use crate::mailbox::Mailbox;
use crate::messages::new_message_id;
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, AgentStatus, ToolError, ToolErrorCode};

use crate::execution::agent::run_sub_agent;
use crate::execution::ctx::{ExecutionCtx, Registered};
use crate::execution::launch::journal_events;
use crate::execution::mail::NewMail;
use crate::execution::restart::{self, Restart, Saved};

use super::spawn::check_room;
use super::{Ending, Team};

/// An agent that works again.
#[derive(Debug)]
pub(crate) struct Roused {
    pub agent: AgentId,
    /// Id of the message that woke it up.
    pub message: String,
}

impl Roused {
    /// What its creator does next.
    pub fn note(&self) -> String {
        format!(
            "{} had finished: it works again on your message, with everything it already knows. \
             Its answer comes as its new result: end your turn, or call `wait_agent`.",
            self.agent
        )
    }
}

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

/// Puts the finished agent called `to` back to work on `mail`. Refused, with the reason, when
/// `me` did not create it or when nothing is expected of it. `None`: nobody has this name.
pub(crate) async fn rouse(
    ctx: &Arc<ExecutionCtx>,
    me: &AgentInfo,
    to: &str,
    mail: &NewMail,
) -> Result<Option<Roused>, ToolError> {
    let Some(target) = finished(ctx, me, to)? else {
        return Ok(None);
    };
    let id = target.id;
    if target.parent.as_ref() != Some(&me.id) {
        let creator = match &target.parent {
            Some(parent) => format!("only {parent}, which created it, can give it more work"),
            None => "only the user can write to it now".to_owned(),
        };
        return Err(ToolError::refused(format!(
            "{id} has finished and reads no message: {creator}. `read_document` gives what it \
             published"
        )));
    }
    if !mail.needs_reply {
        return Err(ToolError::refused(format!(
            "{id} has finished and reads no news. To have it work again, send your message with \
             `needs_reply: true`"
        )));
    }
    let path = ctx.folder.run_events(&ctx.id);
    let saved = tokio::task::spawn_blocking(move || journal_events(&path))
        .await
        .map_err(internal)?
        .map_err(internal)
        .map(|events| restart::fold(&events))?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| ToolError::not_found(format!("agent {id}")))?;
    start_again(ctx, me, &saved, mail).map(Some)
}

/// The agent of this run called `to` that works no more: its id, else its name when it is the
/// only one with it.
fn finished(ctx: &ExecutionCtx, me: &AgentInfo, to: &str) -> Result<Option<AgentInfo>, ToolError> {
    let mut over: Vec<AgentInfo> = ctx
        .agents()
        .into_iter()
        .filter(|a| !a.status.is_live() && a.id != me.id)
        .collect();
    if let Some(at) = over.iter().position(|a| a.id.as_str() == to) {
        return Ok(Some(over.swap_remove(at)));
    }
    over.retain(|a| a.is_called(to));
    if over.len() > 1 {
        let ids: Vec<&str> = over.iter().map(|a| a.id.as_str()).collect();
        return Err(ToolError::invalid(format!(
            "several finished agents are called {to:?}: use the id of one of them ({})",
            ids.join(", ")
        )));
    }
    Ok(over.pop())
}

fn start_again(
    ctx: &Arc<ExecutionCtx>,
    me: &AgentInfo,
    saved: &Saved,
    mail: &NewMail,
) -> Result<Roused, ToolError> {
    let id = &saved.id;
    // The human may write to it at the same moment: one of the two takes it.
    let _reopening = lock(&ctx.services.reopening);
    let _guard = lock(&ctx.spawn_lock);
    if ctx.is_in_talk(id) || ctx.with_agent(id, |e| e.info.status.is_live()) == Some(true) {
        return Err(ToolError::refused(format!(
            "{id} has just started to work again, for somebody else: send your message again"
        )));
    }
    let (team, crew, grant) = ctx
        .with_agent(&me.id, |e| {
            (Arc::clone(&e.team), Arc::clone(&e.crew), e.grant.clone())
        })
        .ok_or_else(|| ToolError::not_found(format!("agent {}", me.id)))?;
    if team.is_completed() || team.is_closed() {
        return Err(ToolError::refused(
            "your own work is over: nobody would read the answer",
        ));
    }
    check_room(ctx, &me.id, &crew)?;
    let grant = grant.ok_or_else(|| internal("the rights of the caller are not known yet"))?;
    let agent =
        restart::definition_within(&crew, me.role, &grant, saved).map_err(ToolError::invalid)?;
    let prompt = saved
        .prompt
        .clone()
        .ok_or_else(|| ToolError::refused(format!("the instructions of {id} are lost")))?;
    // Its worktree may be merged since: its conversation is about files that are gone.
    let place = match &saved.worktree {
        Some(name) => Some(ctx.named_place(name).map_err(|e| {
            ToolError::refused(format!(
                "{id} cannot go on, its files are gone ({}). Create another agent",
                e.message
            ))
        })?),
        None => None,
    };
    let (registered, scope, bounded, mode) = ctx
        .with_agent(id, |e| {
            if let Some(place) = place {
                e.place = place;
            }
            e.inbox = Arc::new(Mailbox::new(id.to_string()));
            e.team.reopen();
            e.told_mail = None;
            let registered = Registered {
                id: id.clone(),
                slot: Arc::clone(&e.slot),
                team: Arc::clone(&e.team),
                workdir: e.workdir.clone(),
            };
            let bounded = e.bounded_by.is_some();
            (registered, e.scope.clone(), bounded, e.settings.mode)
        })
        .ok_or_else(|| ToolError::not_found(format!("agent {id}")))?;
    // Its creator may have got full access since. What the human chose for it stays.
    if bounded && mode == AccessMode::FollowRules {
        ctx.inherit_access(&me.id, id).map_err(internal)?;
    }
    let message = journal(ctx, me, id, mail)?;
    ctx.set_agent_status(id, AgentStatus::Queued);

    let ending = Arc::new(Ending::new());
    let task = run_sub_agent(
        Arc::clone(ctx),
        registered,
        agent,
        &scope,
        saved.step.clone(),
        &prompt,
        Arc::clone(&ending),
        Arc::clone(&team),
        Some(Restart {
            session: saved.session.clone(),
            facts: String::new(),
            account: saved.account.clone(),
            asleep: false,
            waiting: false,
            heard: true,
            unanswered: None,
            messages: Vec::new(),
            questions: Vec::new(),
            down: None,
            again: Some(asked(me, &message, &mail.text)),
        }),
    );
    team.begins_again(id, ending, task);
    Ok(Roused {
        agent: id.clone(),
        message,
    })
}

/// The request is in the journal like any other message, and its reader has it at once.
fn journal(
    ctx: &ExecutionCtx,
    me: &AgentInfo,
    to: &AgentId,
    mail: &NewMail,
) -> Result<String, ToolError> {
    // What it handed back the first time does not answer this.
    ctx.append(ExecutionEvent::Team(TeamEvent::HandedBack {
        agent: to.to_string(),
        hand_back: HandBack::default(),
    }))
    .map_err(internal)?;
    let id = new_message_id();
    ctx.append(ExecutionEvent::AgentMailSent(AgentMailSent {
        id: id.clone(),
        to: to.to_string(),
        from: me.id.to_string(),
        from_name: me.name.clone(),
        text: mail.text.clone(),
        needs_reply: true,
        reply_to: None,
        // Its creator is woken up at its end, whatever happens.
        deadline: None,
    }))
    .map_err(internal)?;
    ctx.append(ExecutionEvent::AgentMailSettled {
        message: id.clone(),
        outcome: MailOutcome::Submitted,
    })
    .map_err(internal)?;
    Ok(id)
}

/// What the agent reads first.
fn asked(me: &AgentInfo, message: &str, text: &str) -> String {
    format!(
        "You had finished your work. {from}, the agent that created you, asks you for more \
         (request {message}):\n\n{text}\n\nThe files may have changed since. When you have \
         finished, call `submit_result` again, then end your turn with your answer: {from} \
         receives both, do not send them with `send_message`.",
        from = me.id,
        text = text.trim()
    )
}

impl Team {
    /// `child` works again: its creator has not read what comes now.
    fn begins_again(&self, child: &AgentId, ending: Arc<Ending>, task: tokio::task::AbortHandle) {
        if let Some(child) = lock(&self.children).get_mut(child) {
            child.ending = ending;
            child.task = task;
            child.told = false;
        }
    }
}

impl ExecutionCtx {
    /// `agent` finished its work: its result answers what its creator asked of it meanwhile.
    pub(crate) fn result_answers(&self, agent: &AgentId) {
        let Some(creator) = self.with_agent(agent, |e| e.info.parent.clone()).flatten() else {
            return;
        };
        let answered: Vec<String> = self.journal.with_state(|state| {
            (state.mail.iter())
                .filter(|m| m.outcome == Some(MailOutcome::Submitted) && m.mail.needs_reply)
                .filter(|m| m.mail.to == agent.as_str() && m.mail.from == creator.as_str())
                .map(|m| m.mail.id.clone())
                .collect()
        });
        for request in answered {
            self.mail_answered(&request);
        }
    }
}
