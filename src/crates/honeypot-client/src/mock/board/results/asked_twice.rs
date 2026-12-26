//! A question asked by a document and by its agent in the conversation: like the service, the demo
//! counts one answer for both.

use honeypot_core::asks_question;

use super::*;
use crate::mock::MockClient;
use crate::results::{AnswerState, GivenAnswer};

/// As the service.
const MAX_ANSWER_CHARS: usize = 4_000;

pub(in crate::mock) fn check_length(text: &str) -> ClientResult<()> {
    match text.trim().chars().count() > MAX_ANSWER_CHARS {
        true => Err(ClientError::Api {
            code: "invalid_answer".into(),
            message: "the answer is too long".into(),
        }),
        false => Ok(()),
    }
}

fn is_open(asked: &AskedQuestion) -> bool {
    let answer = asked.answer.as_ref();
    answer.is_none_or(|answer| answer.state != AnswerState::Delivered)
}

impl State {
    /// The request asks what a document asks. The two versions of a file are no such question.
    fn asks(&self, decision: &Decision, question: &str) -> bool {
        let DecisionBody::Question { text, .. } = &decision.body else {
            return false;
        };
        !self.is_versions(&decision.id) && asks_question(HumanRequestKind::AskHuman, text, question)
    }

    /// The request that waits for the answer to this question of a document.
    pub(super) fn asked_too(
        &self,
        task: &TaskId,
        document: &str,
        question: &str,
    ) -> Option<RequestId> {
        let (card, _) = self.card(task).ok()?;
        let all = known(self, card);
        let of_it = all.iter().filter(|d| d.summary.name == document);
        let mut asked = of_it.flat_map(|d| &d.questions);
        let asked = asked.find(|q| q.question.id == question)?;
        let mut waiting = self.decisions.iter().filter(|d| &d.task == task);
        let found = waiting.find(|d| self.asks(d, &asked.question.text))?;
        Some(found.id.clone())
    }

    /// The question of a document the request asks too.
    fn in_document(&self, decision: &Decision) -> Option<(String, String)> {
        let (card, _) = self.card(&decision.task).ok()?;
        known(self, card).into_iter().find_map(|document| {
            let mut open = document.questions.iter().filter(|q| is_open(q));
            let asked = open.find(|q| self.asks(decision, &q.question.text))?;
            Some((document.summary.name, asked.question.id.clone()))
        })
    }

    /// Refuses the words a document that asks the same would refuse.
    pub(in crate::mock) fn check_reply(
        &self,
        request: &RequestId,
        answer: &Answer,
    ) -> ClientResult<()> {
        let decision = self.decisions.iter().find(|d| &d.id == request);
        match (answer, decision) {
            (Answer::Reply(text), Some(decision)) if self.in_document(decision).is_some() => {
                check_length(text)
            }
            _ => Ok(()),
        }
    }

    /// The document takes what the human said to its agent, which has it already.
    pub(in crate::mock) fn settle_document(&mut self, decision: &Decision, answer: &Answer) {
        let (Answer::Reply(words), Some((name, id))) = (answer, self.in_document(decision)) else {
            return;
        };
        let Ok(document) = document_mut(self, &decision.task, &name) else {
            return;
        };
        let author = document.summary.updated_by.clone();
        let mut questions = document.questions.iter_mut();
        let Some(asked) = questions.find(|q| q.question.id == id) else {
            return;
        };
        let mut options = asked.question.options.iter();
        let option = options.find(|o| o.label.trim() == words.trim());
        asked.answer = Some(GivenAnswer {
            option: option.map(|o| o.id.clone()),
            text: option.is_none().then(|| words.trim().to_owned()),
            by: Author::default(),
            at: Timestamp::now(),
            state: AnswerState::Delivered,
            to: Some(author),
            can_change: false,
        });
    }
}

impl MockClient {
    pub(in crate::mock) fn twin_of(
        &self,
        task: &TaskId,
        document: &str,
        question: &str,
    ) -> Option<RequestId> {
        self.lock().asked_too(task, document, question)
    }
}
