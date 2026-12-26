//! One question asked twice: written in a document, and asked by its agent in the conversation.
//! The phone shows one card; the service counts one answer for both.

use honeypot_client::board::TaskThread;
use honeypot_core::RequestId;
use honeypot_core::projection::ThreadItem;
use honeypot_view::thread::asks_the_same;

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
        } => asks_the_same(Some(*ask), prompt, question).then(|| request.clone()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::{BoardClient, DecisionBody, ServiceClient};
    use honeypot_core::event::HumanRequestKind;
    use honeypot_view::thread::question_parts;

    #[test]
    fn only_the_question_of_an_agent_shares_the_card_of_a_document() {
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
        assert_eq!(in_conversation(&thread, &words).as_ref(), Some(id));

        for kind in [K::Review, K::Question, K::LoopMax, K::StepFailure] {
            for entry in &mut thread.entries {
                if let ThreadItem::Question { ask, .. } = &mut entry.item {
                    *ask = kind;
                }
            }
            assert_eq!(in_conversation(&thread, &words), None, "{kind:?}");
        }
    }
}
