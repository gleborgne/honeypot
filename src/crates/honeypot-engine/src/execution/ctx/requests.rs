//! Questions to the human: ask, answer, withdraw, park.

use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::PendingKind;
use honeypot_core::{
    Actor, AnswerSource, ExecutionEvent, HumanAnswer, HumanRequestKind, RequestId, StepId,
    VersionChoice,
};
use tokio::sync::oneshot;

use crate::error::EngineError;
use crate::messages::{self, AnswerOrigin};
use crate::scheduler::WaitReason;
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::AgentId;

use crate::execution::restart::Asked;

use super::gates::GateHold;
use super::{ExecutionCtx, Pending, PendingTx, ReviewWords};

/// What a human is asked.
pub(crate) struct Question {
    pub kind: HumanRequestKind,
    pub prompt: String,
    /// Suggested answers.
    pub options: Vec<String>,
    /// Files it should show and that nobody wrote.
    pub missing: Vec<String>,
}

/// An `ask_human` of a parked agent: the agent process was stopped while it
/// waited; the answer is delivered here and the session resumed with it.
pub(crate) struct ParkedRequest {
    pub request: RequestId,
    pub prompt: String,
    pub answer: oneshot::Receiver<HumanAnswer>,
}

impl ExecutionCtx {
    // -----------------------------------------------------------------------
    // Human requests
    // -----------------------------------------------------------------------

    /// Journals a `HumanRequested` and waits for the answer. With `slot`, the
    /// calling agent gives its scheduler slot back meanwhile.
    pub async fn ask_human(
        &self,
        step: &StepId,
        kind: HumanRequestKind,
        prompt: String,
        slot: Option<&AgentSlot>,
    ) -> Result<HumanAnswer, EngineError> {
        let question = Question {
            kind,
            prompt,
            options: Vec::new(),
            missing: Vec::new(),
        };
        self.ask_human_as(step, None, question, slot).await
    }

    /// [`Self::ask_human`] on behalf of the agent run `agent`: such a request can
    /// be parked while the agent is stopped ([`Self::park_human_requests`]).
    pub async fn ask_human_as(
        &self,
        step: &StepId,
        agent: Option<&AgentId>,
        question: Question,
        slot: Option<&AgentSlot>,
    ) -> Result<HumanAnswer, EngineError> {
        self.ask_human_about(RequestId::new(), step, agent, question, slot)
            .await
    }

    /// [`Self::ask_human_as`], for a request the journal already speaks of.
    pub async fn ask_human_about(
        &self,
        request: RequestId,
        step: &StepId,
        agent: Option<&AgentId>,
        question: Question,
        slot: Option<&AgentSlot>,
    ) -> Result<HumanAnswer, EngineError> {
        let Question {
            kind,
            prompt,
            options,
            missing,
        } = question;
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(
            request.clone(),
            Pending {
                tx: PendingTx::Human(tx),
                step: step.clone(),
                agent: agent.cloned(),
                prompt: prompt.clone(),
                permission: None,
            },
        );
        if let Err(e) = self.append(ExecutionEvent::HumanRequested {
            request: request.clone(),
            step: step.clone(),
            kind,
            prompt,
            agent: agent.map(ToString::to_string),
            options,
            missing,
        }) {
            lock(&self.pending).remove(&request);
            return Err(e);
        }
        let answer = match slot {
            Some(slot) => slot.wait(WaitReason::Human, self.then_held(rx)).await,
            None => rx.await,
        };
        answer.map_err(|_| EngineError::Invalid(format!("request {request} was dropped")))
    }

    /// Waits again for the answer of a question the journal still has open, on behalf of
    /// `agent`, whose process is gone.
    pub fn reopen_question(&self, step: &StepId, agent: &AgentId, asked: Asked) -> ParkedRequest {
        let (tx, answer) = oneshot::channel();
        match asked.answer {
            Some(known) => {
                let _ = tx.send(known);
            }
            None => {
                lock(&self.pending).insert(
                    asked.request.clone(),
                    Pending {
                        tx: PendingTx::Human(tx),
                        step: step.clone(),
                        agent: Some(agent.clone()),
                        prompt: asked.prompt.clone(),
                        permission: None,
                    },
                );
            }
        }
        ParkedRequest {
            request: asked.request,
            prompt: asked.prompt,
            answer,
        }
    }

    /// When `request` is that of a `human_gate`: what the answer needs to know about the code.
    fn leave_gate(
        &self,
        hold: &GateHold<'_>,
        request: &RequestId,
        answer: &HumanAnswer,
        words: ReviewWords,
        from_device: bool,
    ) -> Result<(), EngineError> {
        let gate = self.journal.with_state(|state| {
            let asked = state.pending.get(request)?;
            match asked.kind {
                PendingKind::Human {
                    kind: kind @ (HumanRequestKind::Review | HumanRequestKind::Question),
                    agent: None,
                    ..
                } => Some((asked.step.clone(), kind == HumanRequestKind::Review)),
                _ => None,
            }
        });
        // A run that stops needs nothing of it, and stays possible when git does not answer.
        match gate {
            Some((step, review)) if *answer != HumanAnswer::Abort => {
                self.close_gate(hold, request, &step, review, words, from_device)
            }
            _ => Ok(()),
        }
    }

    pub fn answer_human(
        &self,
        request: &RequestId,
        answer: HumanAnswer,
        by: Actor,
        source: Option<AnswerSource>,
        words: ReviewWords,
        from: AnswerOrigin,
    ) -> Result<(), EngineError> {
        // From the look at the code to the answer in the journal: one answer at a time, and no
        // agent goes back to work in between.
        let hold = self.hold_gate();
        self.leave_gate(&hold, request, &answer, words, from.device.is_some())?;
        self.settle(request, answer, None, by, source, from)
    }

    /// The human chose between two versions of a file, from their comparison.
    pub fn answer_versions(
        &self,
        request: &RequestId,
        answer: HumanAnswer,
        choice: VersionChoice,
        device: Option<DeviceRef>,
    ) -> Result<(), EngineError> {
        let _hold = self.hold_gate();
        self.settle(
            request,
            answer,
            Some(choice),
            Actor::Human,
            None,
            device.into(),
        )
    }

    /// One answer per request: the first takes it, whatever comes with it.
    fn settle(
        &self,
        request: &RequestId,
        answer: HumanAnswer,
        version: Option<VersionChoice>,
        by: Actor,
        source: Option<AnswerSource>,
        from: AnswerOrigin,
    ) -> Result<(), EngineError> {
        let mut pending = lock(&self.pending);
        match pending.get(request).map(|p| &p.tx) {
            None => return Err(EngineError::UnknownRequest(request.clone())),
            Some(PendingTx::Permission(_)) => {
                return Err(EngineError::WrongAnswerKind(request.clone()));
            }
            Some(PendingTx::Human(_)) => {}
        }
        self.check_team_answer(request, &answer)?;
        self.note_version(request, &answer, version)?;
        // Journal first: the answer is durable before anything reacts to it.
        self.append(ExecutionEvent::HumanAnswered {
            request: request.clone(),
            answer: answer.clone(),
            by: by.clone(),
            source: source.clone(),
            device: from.device,
            message: from.message,
        })?;
        if let Some(Pending {
            tx: PendingTx::Human(tx),
            ..
        }) = pending.remove(request)
        {
            let _ = tx.send(messages::answer_for_agent(&by, source.as_ref(), answer));
        }
        Ok(())
    }

    /// Removes the pending requests `of` accepts, given their step and the agent that
    /// asked (nobody will answer them any more) and returns their ids. Their waiters see the request dropped.
    pub fn withdraw_requests(
        &self,
        of: impl Fn(&StepId, Option<&AgentId>) -> bool,
    ) -> Vec<RequestId> {
        let mut pending = lock(&self.pending);
        let ids: Vec<RequestId> = pending
            .iter()
            .filter(|(_, p)| of(&p.step, p.agent.as_ref()))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            pending.remove(id);
        }
        ids
    }

    /// Withdraws every request of the agent run `agent`, and says it.
    pub fn withdraw_requests_of(&self, agent: &AgentId, reason: &str) -> Result<(), EngineError> {
        let requests = self.withdraw_requests(|_, asked| asked == Some(agent));
        if requests.is_empty() {
            return Ok(());
        }
        self.append(ExecutionEvent::RequestsWithdrawn {
            requests,
            reason: Some(reason.to_owned()),
        })
    }

    /// True when the agent run `agent` waits on an `ask_human` of its own.
    pub fn has_human_requests(&self, agent: &AgentId) -> bool {
        lock(&self.pending)
            .values()
            .any(|p| p.agent.as_ref() == Some(agent) && matches!(p.tx, PendingTx::Human(_)))
    }

    /// Parks the `ask_human` requests of `agent` before its process is stopped:
    /// their answers now go to the returned [`ParkedRequest`]s. The previous
    /// senders are returned too: keep them alive until the process is stopped, so
    /// the agent never sees its pending call fail.
    pub fn park_human_requests(
        &self,
        agent: &AgentId,
    ) -> (Vec<ParkedRequest>, Vec<oneshot::Sender<HumanAnswer>>) {
        let mut parked = Vec::new();
        let mut previous = Vec::new();
        for (request, p) in lock(&self.pending).iter_mut() {
            if p.agent.as_ref() != Some(agent) || !matches!(p.tx, PendingTx::Human(_)) {
                continue;
            }
            let (tx, rx) = oneshot::channel();
            if let PendingTx::Human(old) = std::mem::replace(&mut p.tx, PendingTx::Human(tx)) {
                previous.push(old);
            }
            parked.push(ParkedRequest {
                request: request.clone(),
                prompt: p.prompt.clone(),
                answer: rx,
            });
        }
        (parked, previous)
    }
}
