//! A question asked twice: by a document, and by an agent in the conversation. One answer counts
//! for both, whichever screen it comes from, and the agent that asked has it once.
//!
//! The request of the run is answered first: the engine knows who was the fastest. The document
//! then takes what the journal of the run says, so that a stop in between loses nothing.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_core::answered::DeviceRef;
use honeypot_core::event::HumanAnswer;
use honeypot_core::projection::{PendingKind, TaskRecord, TaskState};
use honeypot_core::{
    Actor, AgentRef, AnswerDelivery, DocumentAnswerDelivery, DocumentRecord, EventEnvelope,
    ExecutionEvent, ExecutionId, ExecutionState, QuestionRecord, RequestId, TaskEvent, TaskId,
    TeamEvent, asks_question,
};
use honeypot_engine::ReviewWords;
use jiff::Timestamp;

use super::answers::{at_work, check_length, look, note, send_kept, takers, withdraw};
use super::clean;
use super::questions::mark_of;
use crate::core::Core;
use crate::error::ApiResult;

/// An agent asks this question in `request`. The two versions of a file are asked in the same way,
/// by the engine: any words would choose one.
fn asks(state: &ExecutionState, request: &RequestId, question: &str) -> bool {
    let of_a_file = |v: &honeypot_core::projection::VersionsRecord| v.versions.request == *request;
    let asked = state.pending.get(request).map(|pending| &pending.kind);
    match asked {
        Some(PendingKind::Human {
            kind,
            prompt,
            agent: Some(_),
            ..
        }) => asks_question(*kind, prompt, question) && !state.team.versions.iter().any(of_a_file),
        _ => false,
    }
}

/// The request of the task that waits for the answer to this question of a document.
pub(super) fn waiting(
    core: &Core,
    record: &TaskRecord,
    question: &str,
) -> Option<(ExecutionId, RequestId)> {
    record.executions.iter().find_map(|run| {
        let found = core.engine.read_state(&run.execution, |state| {
            let mut requests = state.pending.keys();
            requests
                .find(|request| asks(state, request, question))
                .cloned()
        });
        Some((run.execution.clone(), found??))
    })
}

/// The questions of the documents whose answer no agent has.
fn open(state: &TaskState) -> impl Iterator<Item = (&String, &DocumentRecord, &QuestionRecord)> {
    let closed = state.record.as_ref().is_none_or(TaskRecord::is_closed);
    let documents = state.documents.iter().filter(move |_| !closed);
    documents.flat_map(|(name, document)| {
        let asked = document.questions.iter();
        asked
            .filter(|q| !q.answer.as_ref().is_some_and(|a| a.is_delivered()))
            .map(move |q| (name, document, q))
    })
}

pub(super) fn is_open(state: &TaskState) -> bool {
    open(state).next().is_some()
}

/// The task whose documents ask what `request` asks, and wait for the answer too.
fn in_document(core: &Core, execution: &ExecutionId, request: &RequestId) -> Option<TaskId> {
    let task = core.exec_ref(execution)?.task;
    let documents = core.task(&task).ok()?.state();
    let same = core.engine.read_state(execution, |state| {
        open(&documents).any(|(_, _, asked)| asks(state, request, &asked.question.text))
    });
    same?.then_some(task)
}

/// The human answers a request in words. Waits for the gate of the task: never from an async
/// function.
pub(in crate::api) fn reply(
    core: &Core,
    execution: &ExecutionId,
    request: &RequestId,
    text: String,
    words: ReviewWords,
    device: Option<DeviceRef>,
) -> ApiResult<()> {
    let give = |text| {
        let answer = HumanAnswer::Reply { text };
        (core.engine).answer_gate_from(execution, request, answer, words, device)
    };
    let Some(task) = in_document(core, execution, request) else {
        return Ok(give(text)?);
    };
    let runtime = core.task(&task)?;
    let _gate = runtime.gate.blocking_lock();
    // The document would refuse it: then nobody has it.
    check_length(&text)?;
    give(text)?;
    // The agent has its answer: what remains is done again at the next occasion.
    if let Err(e) = look(core, &task, &[]).and_then(|()| send_kept(core, &task)) {
        tracing::warn!(task = %task, error = %e.message, "a document waits for its answer");
    }
    Ok(())
}

/// What the human answered in the conversation.
struct Said {
    to: AgentRef,
    request: RequestId,
    text: String,
    at: Timestamp,
}

/// The last answer to this question in a run, since the document asks it.
fn said(
    run: &ExecutionId,
    events: &[EventEnvelope<ExecutionEvent>],
    asked: &QuestionRecord,
) -> Option<Said> {
    let mut of_files = BTreeSet::new();
    let mut askers = BTreeMap::new();
    let mut said = None;
    for e in events {
        match &e.event {
            ExecutionEvent::Team(TeamEvent::VersionsFound(versions)) => {
                of_files.insert(&versions.request);
            }
            ExecutionEvent::HumanRequested {
                request,
                kind,
                prompt,
                agent: Some(agent),
                ..
            } if !of_files.contains(request)
                && asks_question(*kind, prompt, &asked.question.text) =>
            {
                askers.insert(request, agent);
            }
            ExecutionEvent::HumanAnswered {
                request,
                answer: HumanAnswer::Reply { text },
                by: Actor::Human,
                ..
            } if e.ts >= asked.asked_at => {
                let Some(agent) = askers.get(request) else {
                    continue;
                };
                said = Some(Said {
                    to: AgentRef {
                        execution: run.clone(),
                        agent: (*agent).clone(),
                    },
                    request: request.clone(),
                    text: text.trim().to_owned(),
                    at: e.ts,
                });
            }
            _ => {}
        }
    }
    said
}

/// Gives the documents what the human answered in the conversation. The caller holds the gate of
/// the task, or no agent works yet.
pub(super) fn settle(core: &Core, task: &TaskId) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let state = runtime.state();
    let Some(record) = state.record.as_ref().filter(|_| is_open(&state)) else {
        return Ok(());
    };
    let mut runs = Vec::new();
    for run in &record.executions {
        let events = honeypot_store::read_from(runtime.folder.run_events(&run.execution), 1)?;
        runs.push((&run.execution, events));
    }
    for (name, document, asked) in open(&state) {
        let answers = runs
            .iter()
            .filter_map(|(run, events)| said(run, events, asked));
        if let Some(said) = answers.max_by_key(|said| said.at) {
            take(core, task, &state, record, (name, document, asked), said)?;
        }
    }
    Ok(())
}

fn take(
    core: &Core,
    task: &TaskId,
    state: &TaskState,
    record: &TaskRecord,
    (name, document, asked): (&str, &DocumentRecord, &QuestionRecord),
    said: Said,
) -> ApiResult<()> {
    let before = asked.answer.as_ref();
    let sent = before.and_then(|answer| answer.sent.as_ref());
    let is_same = asked.answer_words().is_some_and(|w| w.trim() == said.text);
    // Journaled for the document already: only the agent that has it remains to note.
    if !(is_same && sent.is_none()) {
        if before.is_some_and(|answer| answer.at >= said.at) {
            return Ok(());
        }
        let waits = sent.filter(|sent| sent.status == AnswerDelivery::Waiting);
        if let Some(sent) = waits
            && !withdraw(core, task, state, Some((name, &asked.question.id)), sent)?
        {
            return Ok(());
        }
        let Some(text) = clean(Some(said.text)) else {
            return Ok(());
        };
        let mut options = asked.question.options.iter();
        let given = match options.find(|option| option.label.trim() == text) {
            Some(option) => (Some(option.id.clone()), None),
            None => (None, Some(text)),
        };
        note(
            core,
            task,
            name,
            (&asked.question.id, &mark_of(&asked.question)),
            given,
        )?;
    }
    if !is_for(core, task, record, document, asked, &said.to) {
        return Ok(());
    }
    let delivery = DocumentAnswerDelivery {
        document: name.to_owned(),
        question: asked.question.id.clone(),
        to: said.to,
        message: said.request.to_string(),
        status: AnswerDelivery::Delivered,
        moving: false,
    };
    core.append_task(task, TaskEvent::DocumentAnswerDelivery(delivery))?;
    Ok(())
}

/// The agent that asked in the conversation is the one the answer of the document goes to.
/// Another one still gets it.
fn is_for(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    document: &DocumentRecord,
    asked: &QuestionRecord,
    asker: &AgentRef,
) -> bool {
    let mut versions = document.versions.iter();
    let asking = versions.find(|v| v.version == asked.version);
    let author = asking.and_then(|v| v.by.agent());
    author == Some(asker)
        || takers(core, task, record, document, asked, &at_work(core, record)).first()
            == Some(asker)
}
