//! What was asked to the human in a task, in the conversation or by a document, seen as one list:
//! the same question asked in both places is one question.

use honeypot_client::board::spoken;
use honeypot_core::projection::ThreadItem;
use jiff::Timestamp;

use super::blocks::answer_text;
use super::page::Page;
use super::waits::asks_the_same;
use super::{author_name, question_parts};
use crate::documents::{answer_words, standing_answer};
use honeypot_i18n::tr;

pub(super) struct Asked {
    /// Its first line, as it was written.
    pub text: String,
    /// Who asks, when it is known.
    pub who: Option<String>,
    pub at: Timestamp,
    /// The words of the answer, and when.
    pub answer: Option<(String, Timestamp)>,
}

/// The withdrawn ones left out: nobody has to answer them.
pub(super) fn all_asked(page: &Page<'_>) -> Vec<Asked> {
    let mut all: Vec<Asked> = page
        .questions
        .iter()
        .map(|q| of_document(q, page))
        .collect();
    for entry in &page.thread.entries {
        let ThreadItem::Question {
            agent,
            ask,
            prompt,
            answer,
            withdrawn,
            ..
        } = &entry.item
        else {
            continue;
        };
        let text = question_parts(prompt).0;
        if text.is_empty() || (*withdrawn && answer.is_none()) {
            continue;
        }
        let answer = answer.as_ref().map(|a| (answer_text(&a.answer), a.at));
        if let Some(known) = all
            .iter_mut()
            .find(|known| asks_the_same(Some(*ask), prompt, &known.text))
        {
            known.answer = known.answer.take().or(answer);
            continue;
        }
        let labelled = agent.as_ref().map(|id| {
            let mut agents = page.runs.iter().flat_map(|run| &run.agents);
            let label = agents.find(|a| a.id == *id).and_then(|a| a.label.clone());
            label.unwrap_or_else(|| spoken(id))
        });
        all.push(Asked {
            text,
            who: labelled,
            at: entry.ts,
            answer,
        });
    }
    all
}

fn of_document(question: &honeypot_client::results::TaskQuestion, page: &Page<'_>) -> Asked {
    let asked = &question.asked;
    Asked {
        text: asked.question.text.trim().to_owned(),
        who: page.author(&question.document).map(author_name),
        at: asked.asked_at,
        answer: standing_answer(asked)
            .map(|a| (answer_words(asked, a), a.at))
            .or_else(|| {
                let talk = asked.talk.as_ref()?;
                Some((tr("ui.document.question.in_talk"), talk.at))
            }),
    }
}
