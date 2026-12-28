//! The human answers a document in the conversation instead of on its card.
//!
//! Their message to the agent that asks, or to one that would take the answer, stands for the
//! answer: nobody asks them again. If it did not answer, the agent says so with its next version,
//! which asks the question again.

use honeypot_core::{
    AgentRef, AnswerDelivery, DocumentDiscussed, DocumentQuestion, DocumentRecord, TaskEvent,
};
use honeypot_store::TaskLayout;

use super::answers::{at_work, delivery_of, takers};
use crate::core::Core;
use crate::error::ApiResult;

/// Notes that the human wrote `message` to `with`. The message left: a failure is only logged.
pub(in crate::api) fn discussed(core: &Core, with: &AgentRef, message: &str) {
    if let Err(e) = note(core, with, message) {
        tracing::warn!(agent = %with.agent, error = %e.message, "a document still waits for its answer");
    }
}

fn note(core: &Core, with: &AgentRef, message: &str) -> ApiResult<()> {
    let Some(run) = core.exec_ref(&with.execution) else {
        return Ok(());
    };
    let runtime = core.task(&run.task)?;
    if runtime.read(|state| {
        state
            .documents
            .values()
            .all(|d| d.open_questions().next().is_none())
    }) {
        return Ok(());
    }
    let state = runtime.state();
    let Some(record) = &state.record else {
        return Ok(());
    };
    let mut live = at_work(core, record);
    live.entry(with.clone()).or_insert(false);
    for (name, document) in &state.documents {
        let mut open = document.open_questions();
        if open.any(|asked| takers(core, &run.task, record, document, asked, &live).contains(with))
        {
            let event = TaskEvent::DocumentDiscussed(DocumentDiscussed {
                document: name.clone(),
                with: with.clone(),
                message: message.to_owned(),
                taken_back: false,
            });
            core.append_task(&run.task, event)?;
        }
    }
    Ok(())
}

/// The human took back a message no agent read: what it stood for is asked again.
pub(in crate::api) fn undiscussed(core: &Core, with: &AgentRef, message: &str) -> ApiResult<()> {
    let Some(run) = core.exec_ref(&with.execution) else {
        return Ok(());
    };
    let stood_for = |document: &DocumentRecord| {
        let talks = document.questions.iter().filter_map(|q| q.talk.as_ref());
        talks.into_iter().any(|talk| talk.message == message)
    };
    let names: Vec<String> = core.task(&run.task)?.read(|state| {
        let documents = state.documents.iter();
        let found = documents.filter(|(_, document)| stood_for(document));
        found.map(|(name, _)| name.clone()).collect()
    });
    for document in names {
        let event = TaskEvent::DocumentDiscussed(DocumentDiscussed {
            document,
            with: with.clone(),
            message: message.to_owned(),
            taken_back: true,
        });
        core.append_task(&run.task, event)?;
    }
    Ok(())
}

/// Leaves out what the human already spoke of in a message the author has not read: it asks again
/// only because it does not know.
pub(super) fn known_to_ask(
    folder: &TaskLayout,
    asked: Vec<DocumentQuestion>,
    current: Option<&DocumentRecord>,
) -> ApiResult<Vec<DocumentQuestion>> {
    let mut kept = Vec::new();
    for question in asked {
        let known = current.and_then(|d| d.question(question.id.trim()));
        let talk = known
            .filter(|known| !known.is_answered())
            .and_then(|known| known.talk.as_ref());
        let unread = match talk {
            Some(talk) => {
                let journal = folder.run_events(&talk.with.execution);
                delivery_of(&honeypot_store::read_from(journal, 1)?, &talk.message)
                    == Some(AnswerDelivery::Waiting)
            }
            None => false,
        };
        if !unread {
            kept.push(question);
        }
    }
    Ok(kept)
}
