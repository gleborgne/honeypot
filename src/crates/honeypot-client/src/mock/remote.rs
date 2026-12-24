//! The phones of the demo: who answered each request, and what its answers and starts set off.

use std::collections::{BTreeMap, HashMap};

use honeypot_core::answered::{
    AnswerEffects, AnsweredBy, AnsweredOutcome, AnsweredRequest, DeviceRef, OutwardAction,
};
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};
use jiff::Timestamp;

use super::*;
use crate::board::{BoardClient, Written};
use crate::remote::RemoteClient;

/// The demo recipe that pushes before it asks anything: those of its root folder all ask first.
const PUSHING_RECIPE: &str = "adversarial-review";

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

    fn launch_effects(
        &self,
        project: &ProjectId,
    ) -> ClientResult<BTreeMap<String, Vec<OutwardAction>>> {
        let mut effects = BTreeMap::new();
        for recipe in self.orchestrations_in(Some(project))? {
            let Ok(mut actions) = self.before_first_gate(project, &recipe.id) else {
                continue;
            };
            if recipe.id == PUSHING_RECIPE {
                actions.extend([OutwardAction::Push, OutwardAction::PullRequest]);
            }
            effects.insert(recipe.id, actions);
        }
        Ok(effects)
    }

    fn write_to_task_from(
        &self,
        _device: &DeviceRef,
        task: &TaskId,
        message: OutgoingMessage,
    ) -> ClientResult<Written> {
        self.write_to_task(task, message, None)
    }
}
