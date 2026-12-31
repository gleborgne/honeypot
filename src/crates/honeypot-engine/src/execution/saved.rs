//! The agents of a run as its journal left them: who they are, how far they got, and what they
//! were still waiting for.

use std::path::Path;

use honeypot_core::{
    Attachment, ContextUse, EventEnvelope, ExecutionEvent, HandBack, HumanAnswer, HumanRequestKind,
    Progress, RequestId, RunsOn, SessionSettings, StepId, TeamChoice, TeamEvent, projection,
};

use crate::accounts::key_of;
use crate::mailbox::InboxMessage;
use crate::scheduler::QuotaKey;
use crate::tools::{AgentId, AgentStatus, Role};
use crate::unread::Sent;

use super::team::Needs;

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
    pub(super) key: Option<String>,
    pub prompt: Option<String>,
    pub(super) needs: Needs,
    pub(super) runs_on: RunsOn,
    pub status: AgentStatus,
    /// Sequence number of the last change of `status`.
    pub(super) status_seq: u64,
    pub progress: Option<Progress>,
    pub request: Option<String>,
    /// Definition its last session ran: its own, or a quota fallback.
    pub running_as: Option<String>,
    pub session: Option<String>,
    /// The account of its last session.
    pub account: Option<QuotaKey>,
    pub last_message: Option<String>,
    pub(super) last_error: Option<String>,
    pub(super) heard: bool,
    pub settings: SessionSettings,
    pub context: ContextUse,
    pub(super) unanswered: Option<(String, Vec<Attachment>)>,
    pub(super) sent: Sent,
    pub(super) down: Option<(String, Option<TeamChoice>)>,
    /// It had failed for this reason, the human puts it back to work, and it has not begun yet.
    pub(super) again: Option<String>,
    pub(super) hand_back: Option<HandBack>,
    /// What it asked the human and did not read the answer of.
    pub(super) questions: Vec<Asked>,
}

/// A question of an agent (`ask_human`) that its process never got the answer of.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    pub request: RequestId,
    pub prompt: String,
    /// The human answered while the service was about to stop.
    pub answer: Option<HumanAnswer>,
}

impl Saved {
    /// The human messages that wait for it, when it goes on: with their images from `dir`.
    pub fn unread(&self, dir: &Path) -> Vec<InboxMessage> {
        match self.status.is_live() {
            true => self.sent.unread(dir),
            false => Vec::new(),
        }
    }

    /// The questions that still hold when it comes back. Without its session, or when it was
    /// stopped, it would not know what the answers are about.
    pub(super) fn kept_questions(&self) -> &[Asked] {
        let keeps = self.status == AgentStatus::Running
            && self.session.is_some()
            && self.down.is_none()
            && self.again.is_none()
            && self.unanswered.is_none();
        if keeps { &self.questions } else { &[] }
    }

    /// It goes on: it has read the answers it was given.
    pub(super) fn read_answers(&mut self) {
        self.questions.retain(|q| q.answer.is_none());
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
                worker,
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
                        worker: *worker,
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
                    questions: Vec::new(),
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
            ExecutionEvent::HumanRequested {
                request,
                kind: HumanRequestKind::AskHuman,
                prompt,
                agent: Some(agent),
                ..
            } => find(&mut out, agent, &mut |s| {
                s.questions.push(Asked {
                    request: request.clone(),
                    prompt: prompt.clone(),
                    answer: None,
                });
            }),
            ExecutionEvent::HumanAnswered {
                request, answer, ..
            } => {
                for asked in out.iter_mut().flat_map(|s| &mut s.questions) {
                    if asked.request == *request {
                        asked.answer = Some(answer.clone());
                    }
                }
            }
            ExecutionEvent::RequestsWithdrawn { requests, .. } => {
                for s in &mut out {
                    s.questions.retain(|q| !requests.contains(&q.request));
                }
            }
            ExecutionEvent::AgentMessage { agent, text, .. } => {
                find(&mut out, agent, &mut |s| {
                    s.read_answers();
                    s.last_message = Some(text.clone());
                    s.heard = true;
                });
            }
            ExecutionEvent::ToolCall { agent, .. }
            | ExecutionEvent::AgentTurnCompleted { agent, .. } => {
                find(&mut out, agent, &mut |s| {
                    s.read_answers();
                    s.heard = true;
                });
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

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::EventPayload;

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
            worker: false,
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
