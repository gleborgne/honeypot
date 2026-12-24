//! The phones of the demo: who answered each request, and what its answers set off.

use std::collections::HashMap;

use honeypot_core::answered::{
    AnswerEffects, AnsweredBy, AnsweredOutcome, AnsweredRequest, DeviceRef, OutwardAction,
};
use honeypot_core::{ChatId, ExecutionId, RequestId};
use jiff::Timestamp;

use super::*;
use crate::remote::RemoteClient;

pub(super) type Answers = HashMap<RequestId, AnsweredRequest>;

/// Notes an answer given on the PC; [`RemoteClient::answer_from`] adds its phone.
pub(super) fn note(answers: &mut Answers, request: &RequestId, answer: &Answer) {
    let outcome = match answer {
        Answer::Allow(_) | Answer::AllowFolder(..) => AnsweredOutcome::Allowed,
        Answer::Deny => AnsweredOutcome::Denied,
        Answer::Approve => AnsweredOutcome::Approved,
        Answer::RequestChanges => AnsweredOutcome::ChangesRequested,
        _ => AnsweredOutcome::Answered,
    };
    let answered = AnsweredRequest {
        outcome,
        by: AnsweredBy::Pc,
        device: None,
        at: Timestamp::now(),
    };
    answers.insert(request.clone(), answered);
}

impl MockClient {
    fn sign(&self, request: &RequestId, device: &DeviceRef) {
        if let Some(answered) = self.lock().answers.get_mut(request) {
            answered.by = AnsweredBy::Phone;
            answered.device = Some(device.clone());
        }
    }
}

impl RemoteClient for MockClient {
    fn answer_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        answer: AnswerRequest,
    ) -> ClientResult<()> {
        self.answer(request, answer)?;
        self.sign(request, device);
        Ok(())
    }

    fn answer_chat_from(
        &self,
        device: &DeviceRef,
        chat: &ChatId,
        request: &RequestId,
        allow: bool,
    ) -> ClientResult<()> {
        self.answer_chat(chat, request, allow)?;
        let answer = if allow {
            Answer::Allow(PermissionScope::Once)
        } else {
            Answer::Deny
        };
        note(&mut self.lock().answers, request, &answer);
        self.sign(request, device);
        Ok(())
    }

    fn answered(&self, request: &RequestId) -> ClientResult<AnsweredRequest> {
        self.lock()
            .answers
            .get(request)
            .cloned()
            .ok_or_else(|| ClientError::NotFound(request.to_string()))
    }

    fn answer_effects(
        &self,
        _execution: &ExecutionId,
        request: &RequestId,
    ) -> ClientResult<AnswerEffects> {
        let next = match request.as_str() {
            "req-diff" => vec![OutwardAction::Push, OutwardAction::PullRequest],
            _ => Vec::new(),
        };
        Ok(AnswerEffects {
            next,
            ..AnswerEffects::default()
        })
    }
}
