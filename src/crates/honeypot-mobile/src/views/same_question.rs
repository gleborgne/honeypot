//! One question asked twice: written in a document, and asked by its agent in the conversation.
//! One answer counts for both, whichever screen it comes from.

use honeypot_client::board::TaskThread;
use honeypot_client::results::{AnswerState, QuestionReply, TaskQuestion};
use honeypot_client::{ClientError, Decision};
use honeypot_core::event::HumanRequestKind;
use honeypot_core::projection::ThreadItem;
use honeypot_core::{RequestId, same_question};
use honeypot_view::thread::question_parts;

use super::logbook::or_nothing;
use crate::caller::Pc;
use crate::refusal::Answer;

/// What is asked in the conversation is this question of a document. Only an agent asks a question
/// twice: a review, a gate of the recipe, a failure and a permission are answered on their own
/// screen, because any words given to them let the work go on.
fn asks_the_same(ask: HumanRequestKind, prompt: &str, question: &str) -> bool {
    let by_an_agent = matches!(
        ask,
        HumanRequestKind::AskHuman | HumanRequestKind::AskParent
    );
    by_an_agent && same_question(&question_parts(prompt).0, question)
}

/// The request of the conversation that waits for the answer to this question of a document.
pub(super) fn in_conversation(thread: &TaskThread, question: &str) -> Option<RequestId> {
    let mut entries = thread.entries.iter();
    entries.find_map(|entry| match &entry.item {
        ThreadItem::Question {
            request,
            ask,
            prompt,
            answer: None,
            withdrawn: false,
            ..
        } => asks_the_same(*ask, prompt, question).then(|| request.clone()),
        _ => None,
    })
}

/// The question of a document this request of the conversation asks too, while nobody answered it.
fn in_document<'a>(
    thread: &TaskThread,
    questions: &'a [TaskQuestion],
    request: &RequestId,
) -> Option<&'a TaskQuestion> {
    let open = |question: &&TaskQuestion| {
        let answer = question.asked.answer.as_ref();
        answer.is_none_or(|answer| answer.state == AnswerState::Removed)
    };
    let mut open = questions.iter().filter(open);
    open.find(|q| in_conversation(thread, &q.asked.question.text).as_ref() == Some(request))
}

/// Gives the document what the human answers in the conversation, before the agent has it. The
/// text of a request never changes: the question found now is the one the human read, and its mark
/// makes the service refuse any other. A document that refuses keeps its own card, and the answer
/// still goes to who asked.
pub(super) fn answer_document(pc: &Pc<'_>, decision: &Decision, words: &str) -> Answer<()> {
    let task = &decision.task;
    let questions = or_nothing(pc.task_questions(task))?;
    if questions.is_empty() {
        return Ok(());
    }
    let thread = pc.thread(task)?;
    let Some(found) = in_document(&thread, &questions, &decision.id) else {
        return Ok(());
    };
    let question = &found.asked.question;
    let mut options = question.options.iter();
    let reply = match options.find(|option| option.label.trim() == words) {
        Some(option) => QuestionReply::Option(option.id.clone()),
        None => QuestionReply::Text(words.to_owned()),
    };
    let asked = (question.id.as_str(), found.asked.mark.as_deref());
    match pc.answer_question_seen(task, &found.document, asked, &reply) {
        Err(error @ ClientError::Unauthorized) => Err(error.into()),
        Err(error) if !error.is_refusal() => Err(error.into()),
        Err(error) => {
            tracing::warn!(%error, "the document did not take the answer of the conversation");
            Ok(())
        }
        Ok(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::results::ResultsClient;
    use honeypot_client::{BoardClient, DecisionBody, ServiceClient};

    #[test]
    fn only_the_question_of_an_agent_takes_the_answer_of_a_document() {
        use HumanRequestKind as K;
        let client = MockClient::new();
        let inbox = client.inbox().expect("inbox");
        let (task, id, text) = (inbox.iter())
            .find_map(|decision| match &decision.body {
                DecisionBody::Question { text, .. } if decision.task.as_str() == "t-csv" => {
                    Some((&decision.task, &decision.id, text))
                }
                _ => None,
            })
            .expect("a question of the conversation");
        let mut thread = client.thread(task).expect("thread");
        let words = question_parts(text).0;
        let mut questions = client.task_questions(&"t-schema".into()).expect("all");
        questions[0].asked.question.text.clone_from(&words);
        assert_eq!(in_conversation(&thread, &words).as_ref(), Some(id));
        assert!(in_document(&thread, &questions, id).is_some());

        for kind in [K::Review, K::Question, K::LoopMax, K::StepFailure] {
            for entry in &mut thread.entries {
                if let ThreadItem::Question { ask, .. } = &mut entry.item {
                    *ask = kind;
                }
            }
            assert_eq!(in_conversation(&thread, &words), None, "{kind:?}");
            assert!(in_document(&thread, &questions, id).is_none(), "{kind:?}");
        }
    }
}
