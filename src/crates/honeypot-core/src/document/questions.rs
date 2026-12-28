//! The questions of a document as its journal leaves them.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Actor, AgentRef, DocumentRecord};
use crate::ExecutionId;
use crate::event::{
    AnswerDelivery, DocumentAnswerDelivery, DocumentDiscussed, DocumentQuestion,
    DocumentQuestionAnswered, HumanRequestKind,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionRecord {
    #[serde(flatten)]
    pub question: DocumentQuestion,
    /// The version that asked it first.
    pub version: u32,
    /// The run of that version, which may be forgotten before the question is.
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    pub asked_at: Timestamp,
    #[serde(default)]
    pub answer: Option<AnswerRecord>,
    /// The human wrote to its agent since, without the card.
    #[serde(default)]
    pub talk: Option<TalkRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkRecord {
    pub with: AgentRef,
    pub message: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerRecord {
    #[serde(default)]
    pub option: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    pub by: Actor,
    pub at: Timestamp,
    /// The message that carries it. `None`: no agent could take it yet.
    #[serde(default)]
    pub sent: Option<SentAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentAnswer {
    pub to: AgentRef,
    pub message: String,
    pub status: AnswerDelivery,
    pub at: Timestamp,
    /// On its way to another agent: see [`DocumentAnswerDelivery::moving`].
    #[serde(default)]
    pub moving: bool,
}

/// The same words, whatever the capitals, the spaces and the mark at the end: the question of a
/// document is often asked in the conversation too.
pub fn same_question(a: &str, b: &str) -> bool {
    let bare = |text: &str| {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let text = words.join(" ");
        text.trim_end_matches([' ', '?', '.', '!', '…', '\u{a0}', '\u{202f}'])
            .to_owned()
    };
    let (a, b) = (bare(a), bare(b));
    !a.is_empty() && a == b
}

/// What is asked in the conversation is this question of a document: its first line says the same.
/// Only an agent asks a question twice: a review, a step of the recipe that waits, a failure and a
/// permission are answered on their own card, because any words given to them let the work go on.
pub fn asks_question(ask: HumanRequestKind, prompt: &str, question: &str) -> bool {
    let by_an_agent = matches!(
        ask,
        HumanRequestKind::AskHuman | HumanRequestKind::AskParent
    );
    let first = prompt.trim().lines().next().unwrap_or_default();
    by_an_agent && same_question(first, question)
}

impl AnswerRecord {
    /// An agent has it: too late to change it.
    pub fn is_delivered(&self) -> bool {
        self.sent
            .as_ref()
            .is_some_and(|s| s.status == AnswerDelivery::Delivered)
    }
}

impl QuestionRecord {
    pub fn is_open(&self) -> bool {
        self.answer.is_none()
    }

    /// The human still has to answer: nothing was said, on the card or in the conversation, or the
    /// answer was taken back before an agent read it.
    pub fn needs_answer(&self) -> bool {
        !self.is_answered() && self.talk.is_none()
    }

    /// With the card, and the answer was not taken back.
    pub fn is_answered(&self) -> bool {
        let sent = self.answer.as_ref().and_then(|a| a.sent.as_ref());
        !self.is_open() && sent.is_none_or(|s| s.status != AnswerDelivery::Removed)
    }

    /// The answer in words: the label of the option, then what the human wrote.
    pub fn answer_words(&self) -> Option<String> {
        let answer = self.answer.as_ref()?;
        let option = answer.option.as_deref().map(|id| {
            let known = self.question.option(id);
            known.map_or(id, |o| o.label.as_str())
        });
        let words: Vec<&str> = option.into_iter().chain(answer.text.as_deref()).collect();
        Some(words.join("\n\n"))
    }
}

impl DocumentRecord {
    pub fn question(&self, id: &str) -> Option<&QuestionRecord> {
        self.questions.iter().find(|q| q.question.id == id)
    }

    /// Those the human still has to answer.
    pub fn open_questions(&self) -> impl Iterator<Item = &QuestionRecord> {
        self.questions.iter().filter(|q| q.needs_answer())
    }

    /// The questions the version `version` asks: `asked` is the whole list of those still open.
    /// An answered one stays as it was asked, whatever the new text says.
    pub(super) fn ask(
        &mut self,
        at: Timestamp,
        version: u32,
        execution: Option<&ExecutionId>,
        asked: &[DocumentQuestion],
    ) {
        self.questions.retain_mut(|known| {
            if known.is_answered() {
                return true;
            }
            let again = asked.iter().find(|q| q.id == known.question.id);
            if known.talk.is_some() {
                // Read, and asked again: what the human wrote did not answer it.
                if again.is_none() {
                    return true;
                }
                known.talk = None;
                known.asked_at = at;
            }
            if let Some(again) = again.filter(|again| **again != known.question) {
                known.question.clone_from(again);
                // The answer taken back was to other words.
                known.answer = None;
            }
            again.is_some()
        });
        for question in asked {
            if self.question(&question.id).is_none() {
                self.questions.push(QuestionRecord {
                    question: question.clone(),
                    version,
                    execution: execution.cloned(),
                    asked_at: at,
                    answer: None,
                    talk: None,
                });
            }
        }
    }

    pub(crate) fn answer(&mut self, at: Timestamp, answered: &DocumentQuestionAnswered) {
        if let Some(question) = self.question_mut(&answered.question) {
            question.answer = Some(AnswerRecord {
                option: answered.option.clone(),
                text: answered.text.clone(),
                by: answered.by.clone(),
                at,
                sent: None,
            });
        }
    }

    pub(crate) fn answer_sent(&mut self, at: Timestamp, delivery: &DocumentAnswerDelivery) {
        let question = self.question_mut(&delivery.question);
        if let Some(answer) = question.and_then(|q| q.answer.as_mut()) {
            answer.sent = Some(SentAnswer {
                to: delivery.to.clone(),
                message: delivery.message.clone(),
                status: delivery.status,
                at,
                moving: delivery.moving,
            });
        }
    }

    pub(crate) fn discussed(&mut self, at: Timestamp, discussed: &DocumentDiscussed) {
        for question in &mut self.questions {
            let talk = question.talk.as_ref();
            if discussed.taken_back {
                if talk.is_some_and(|talk| talk.message == discussed.message) {
                    question.talk = None;
                }
            } else if question.needs_answer() {
                question.talk = Some(TalkRecord {
                    with: discussed.with.clone(),
                    message: discussed.message.clone(),
                    at,
                });
            }
        }
    }

    fn question_mut(&mut self, id: &str) -> Option<&mut QuestionRecord> {
        self.questions.iter_mut().find(|q| q.question.id == id)
    }
}
