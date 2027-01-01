//! A question a document asks the human: the same card at the top of the document, in the list of
//! what waits in the task, and on the phone.

use honeypot_client::board::Author;
use honeypot_client::results::{AnswerState, AskedQuestion, GivenAnswer};
use honeypot_core::{Actor, RequestId};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::board::{RequestHead, at_words};
use crate::thread::author_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionCard {
    pub document: String,
    /// Of the document.
    pub title: String,
    /// The one that asks, and that `place` opens.
    pub version: u32,
    /// Of the question, in its document.
    pub id: String,
    /// Of the text on this card: sent with the answer, so that it never goes to another text.
    pub mark: Option<String>,
    /// Its title and its colour: never amber unless the same question holds the work.
    pub head: RequestHead,
    pub text: String,
    /// What the answer changes.
    pub why: Option<String>,
    /// "Asked by Dev, in Plan, version 3".
    pub asked: String,
    /// The end of `asked`, that opens the document: "Plan, version 3".
    pub place: String,
    /// Empty: only a free answer.
    pub choices: Vec<Choice>,
    /// The same question waits in the conversation: answer this request too, with the same words.
    /// The person answers once.
    pub request: Option<RequestId>,
    pub answered: Option<Answered>,
    /// "You wrote to Dev about it at 15:52…": nobody waits for the card, which still answers.
    pub talk: Option<String>,
    /// Why nobody can answer now: the buttons are faded with it.
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// The one the author would take: the only dark button. Said to a screen reader too.
    pub recommended: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// "You answered “No”, at 10:31".
    pub text: String,
    /// What becomes of it: "Dev will read it at its next turn…".
    pub note: Option<String>,
    /// "Change", while no agent read it.
    pub change: Option<String>,
    /// No agent has it, nor will read it by itself.
    pub kept: bool,
}

impl QuestionCard {
    pub fn is_open(&self) -> bool {
        self.answered.is_none() && self.talk.is_none()
    }

    /// The same question waits in the conversation, where it holds the work or not.
    pub(crate) fn also_asked(mut self, request: RequestId, held: bool) -> Self {
        self.head = RequestHead::of(held);
        self.request = Some(request);
        self
    }
}

/// `by`: who wrote the document, when it is known. `cut`: HoneyPot does not answer.
pub fn question_card(
    (document, title): (&str, &str),
    asked: &AskedQuestion,
    by: Option<&Author>,
    cut: bool,
    now: Timestamp,
) -> QuestionCard {
    let question = &asked.question;
    let place = trf(
        "ui.document.named_version",
        &[
            ("title", title.trim().to_owned()),
            ("version", asked.version.to_string()),
        ],
    );
    let choices = question.options.iter().map(|option| Choice {
        id: option.id.clone(),
        label: option.label.clone(),
        recommended: (question.recommended.as_ref() == Some(&option.id))
            .then(|| tr("ui.document.question.recommended")),
    });
    // By an agent: the human does not ask themselves.
    let by = by.filter(|by| by.actor != Actor::Human).map(author_name);
    QuestionCard {
        document: document.to_owned(),
        title: title.trim().to_owned(),
        version: asked.version,
        id: question.id.clone(),
        mark: asked.mark.clone(),
        head: RequestHead::of(false),
        text: question.text.trim().to_owned(),
        why: Some(question.why.trim().to_owned()).filter(|why| !why.is_empty()),
        asked: match by {
            Some(who) => trf(
                "ui.document.question.asked_by",
                &[("who", who), ("place", place.clone())],
            ),
            None => trf("ui.document.question.asked_in", &[("place", place.clone())]),
        },
        place,
        choices: choices.collect(),
        request: None,
        answered: standing_answer(asked).map(|answer| answered(asked, answer, cut, now)),
        talk: asked
            .talk
            .as_ref()
            .filter(|_| standing_answer(asked).is_none())
            .map(|talk| {
                let when = at_words(talk.at, now);
                let who = author_name(&talk.with);
                trf(
                    "ui.document.question.talked",
                    &[("who", who), ("when", when)],
                )
            }),
        refused: cut.then(|| tr("ui.glance.cut.refused")),
    }
}

/// The answer that still counts: one taken back is no answer.
pub(crate) fn standing_answer(asked: &AskedQuestion) -> Option<&GivenAnswer> {
    let answer = asked.answer.as_ref()?;
    (answer.state != AnswerState::Removed).then_some(answer)
}

/// "No", "No. Read each part first.", or the own words of the human.
pub(crate) fn answer_words(asked: &AskedQuestion, answer: &GivenAnswer) -> String {
    let option = answer.option.as_ref().map(|id| {
        let known = asked.question.option(id);
        known.map_or(id.as_str(), |option| option.label.trim())
    });
    let text = answer.text.as_deref().map(str::trim);
    let parts = option.into_iter().chain(text.filter(|t| !t.is_empty()));
    parts.collect::<Vec<_>>().join(". ")
}

fn answered(asked: &AskedQuestion, answer: &GivenAnswer, cut: bool, now: Timestamp) -> Answered {
    let who = answer.to.as_ref().map(author_name);
    let can_change = answer.can_change && !cut;
    let named = |key: &str, plain: &str| match &who {
        Some(who) => trf(key, &[("who", who.clone())]),
        None => tr(plain),
    };
    Answered {
        text: trf(
            "ui.document.question.answered",
            &[
                ("answer", answer_words(asked, answer)),
                ("when", at_words(answer.at, now)),
            ],
        ),
        note: match answer.state {
            AnswerState::Kept => Some(tr("ui.document.question.kept")),
            AnswerState::Waiting => Some(named(
                "ui.document.question.waiting",
                "ui.document.question.waiting_plain",
            )),
            AnswerState::Delivered => Some(named(
                "ui.document.question.read",
                "ui.document.question.read_plain",
            )),
            AnswerState::Removed => None,
        },
        change: can_change.then(|| tr("ui.document.question.change")),
        kept: answer.state == AnswerState::Kept,
    }
}
