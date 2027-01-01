//! The answers of the human to the questions of the documents, and the messages that carry them.
//!
//! An answer is journaled first, then left in the mailbox of its author for the end of its turn.
//! When nobody can take it, it is kept until an agent that carries the work on starts, or until
//! the human sends it: see [`super::answers_together`]. Those that leave at the same time share
//! one message. The
//! journal of the run says whether a message is there and whether it was read: it is asked before
//! anything is sent again, so that a restart never sends an answer twice.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::answered::DeviceRef;
use honeypot_core::event::HumanAnswer;
use honeypot_core::projection::{TaskRecord, TaskState};
use honeypot_core::{
    Actor, AgentRef, AnswerDelivery, AnswerRecord, DocumentAnswerDelivery,
    DocumentQuestionAnswered, DocumentRecord, EventEnvelope, ExecutionEvent, ExecutionId,
    ExecutionStatus, MessageDelivery, QuestionRecord, SentAnswer, TaskEvent, TaskId,
};
use honeypot_engine::messages::SentMessage;
use honeypot_engine::{EngineError, ReviewWords};
use honeypot_harness::UserMessage;
use jiff::Timestamp;
use serde::Deserialize;

use super::asked_twice;
use super::questions::mark_of;
use super::{DocumentDetail, clean, detail, document, is_live, line_of, name_of, with_documents};
use crate::AppState;
use crate::api::thread::reachable;
use crate::api::{ApiJson, task_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

const MAX_ANSWER_CHARS: usize = 4000;

/// One of `option` and `text`.
#[derive(Debug, Clone, Deserialize)]
pub struct AnswerBody {
    #[serde(default)]
    pub(super) option: Option<String>,
    #[serde(default)]
    pub(super) text: Option<String>,
    /// The `mark` of the question the human had before them. Absent: not compared.
    #[serde(default)]
    pub(super) mark: Option<String>,
    /// The paired phone it comes from: the journal of a run keeps it, when an agent asks the same
    /// in the conversation.
    #[serde(default)]
    pub(super) device: Option<DeviceRef>,
}

/// `POST /tasks/{t}/documents/{name}/questions/{question}/answer`.
pub async fn post(
    State(state): State<AppState>,
    Path((task, name, question)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<AnswerBody>,
) -> ApiResult<Json<DocumentDetail>> {
    let core = Arc::clone(&state.core);
    let task = task_id(task);
    let runtime = core.task(&task)?;
    let _gate = runtime.gate.lock().await;
    // It reads the journals of the runs.
    let answered = tokio::task::spawn_blocking(move || {
        let name = name_of(&name)?;
        answer(&core, &task, &name, &question, body)?;
        with_documents(&core, &task, |runtime, state| {
            detail(&core, &task, runtime, state, &name, None)
        })
    });
    answered.await.map_err(ApiError::internal)?.map(Json)
}

/// The caller holds the gate of the task, as for every function below.
fn answer(core: &Core, task: &TaskId, name: &str, id: &str, body: AnswerBody) -> ApiResult<()> {
    let given = give(core, task, name, id, body);
    // Refused too: its message may have carried other answers, which are to give again.
    spread(core, task);
    given
}

/// Sends what nobody has. The answers are safe: what remains is done again at the next occasion.
/// Who has one from the conversation comes first: it is not sent there again.
pub(super) fn spread(core: &Core, task: &TaskId) {
    if let Err(e) = look(core, task, &[]).and_then(|()| send_kept(core, task)) {
        tracing::warn!(task = %task, error = %e.message, "an answer is kept for later");
    }
}

/// What the body answers, if the document still asks it in the words the human saw.
pub(super) fn check<'a>(
    state: &'a TaskState,
    name: &str,
    id: &str,
    body: AnswerBody,
) -> ApiResult<(&'a QuestionRecord, Option<String>, Option<String>)> {
    let asked = question(document(state, name)?, id)?;
    let seen = mark_of(&asked.question);
    if body.mark.as_ref().is_some_and(|mark| *mark != seen) {
        return Err(question_changed(id));
    }
    let (option, text) = checked(asked, body)?;
    Ok((asked, option, text))
}

/// Journals an answer. [`spread`] then sends it.
pub(super) fn give(
    core: &Core,
    task: &TaskId,
    name: &str,
    id: &str,
    body: AnswerBody,
) -> ApiResult<()> {
    look(core, task, &[])?;
    let state = with_documents(core, task, |_, state| Ok(state.clone()))?;
    let device = body.device.clone();
    let (asked, option, text) = check(&state, name, id, body)?;
    let seen = mark_of(&asked.question);
    // Asked in the conversation too: this answer is also the one of that request.
    let twin = (state.record.as_ref())
        .and_then(|record| asked_twice::waiting(core, record, &asked.question.text));
    if let Some(before) = &asked.answer {
        let sent = before.sent.as_ref();
        let gone = sent.is_some_and(|s| s.status == AnswerDelivery::Removed);
        let is_same = before.option == option && before.text == text && !gone;
        if is_same && (twin.is_none() || before.is_delivered()) {
            return Ok(());
        }
        let waiting = sent.filter(|s| s.status == AnswerDelivery::Waiting);
        let too_late = match waiting {
            Some(sent) => !withdraw(core, task, &state, Some((name, id)), sent)?,
            None => before.is_delivered(),
        };
        if too_late {
            look(core, task, &[])?;
            return Err(ApiError::conflict(
                "answer_delivered",
                format!("an agent already read the answer to `{id}`: write it a message"),
            ));
        }
    }
    let told = match twin {
        Some((run, request)) => {
            let label = |id: &String| asked.question.option(id).map(|o| o.label.clone());
            let words = option.as_ref().and_then(label).or_else(|| text.clone());
            let text = words.unwrap_or_default();
            let (answer, words) = (HumanAnswer::Reply { text }, ReviewWords::default());
            match (core.engine).answer_gate_from(&run, &request, answer, words, device) {
                Ok(()) => true,
                // Somebody was faster there, or it does not wait any more.
                Err(EngineError::UnknownRequest(_) | EngineError::UnknownExecution(_)) => false,
                Err(e) => return Err(e.into()),
            }
        }
        None => false,
    };
    match note(core, task, name, (id, &seen), (option, text)) {
        // The agent has the answer, and already wrote its document again.
        Err(e) if told => {
            tracing::debug!(task = %task, error = %e.message, "the question left with its answer");
            Ok(())
        }
        noted => noted,
    }
}

/// Journals the answer to the question `id`, if the document still asks it in the words of `seen`.
pub(super) fn note(
    core: &Core,
    task: &TaskId,
    name: &str,
    (id, seen): (&str, &str),
    (option, text): (Option<String>, Option<String>),
) -> ApiResult<()> {
    let event = TaskEvent::DocumentQuestionAnswered(DocumentQuestionAnswered {
        document: name.to_owned(),
        question: id.to_owned(),
        option,
        text,
        by: Actor::Human,
    });
    // An agent may have published meanwhile. Nobody can until this is written.
    with_documents(core, task, |_, state| {
        let now = document(state, name)?.question(id);
        match now.is_some_and(|now| mark_of(&now.question) == seen) {
            true => Ok(core.append_task(task, event).map(drop)?),
            false => Err(question_changed(id)),
        }
    })
}

fn question_changed(id: &str) -> ApiError {
    ApiError::conflict(
        "question_changed",
        format!("the document does not ask `{id}` in these words any more: read it again"),
    )
}

fn question<'a>(record: &'a DocumentRecord, id: &str) -> ApiResult<&'a QuestionRecord> {
    record.question(id).ok_or_else(|| {
        let known: Vec<&str> = (record.questions.iter())
            .map(|q| q.question.id.as_str())
            .collect();
        ApiError::not_found(
            "unknown_question",
            format!("no question {id:?} (its questions: {})", known.join(", ")),
        )
    })
}

fn checked(
    asked: &QuestionRecord,
    body: AnswerBody,
) -> ApiResult<(Option<String>, Option<String>)> {
    let invalid = |message: &str| Err(ApiError::invalid("invalid_answer", message));
    match (clean(body.option), clean(body.text)) {
        (Some(option), None) if asked.question.option(&option).is_none() => {
            invalid("the question has no such option")
        }
        (Some(_), Some(_)) | (None, None) => invalid("give either an option or a text"),
        (option, text) => {
            check_length(text.as_deref().unwrap_or_default())?;
            Ok((option, text))
        }
    }
}

pub(super) fn check_length(text: &str) -> ApiResult<()> {
    match text.trim().chars().count() > MAX_ANSWER_CHARS {
        true => Err(ApiError::invalid(
            "invalid_answer",
            "the answer is too long",
        )),
        false => Ok(()),
    }
}

/// `false`: it was read.
pub(in crate::api) fn take_back(core: &Core, to: &AgentRef, message: &str) -> ApiResult<bool> {
    let run = core.exec_ref(&to.execution).ok_or_else(|| {
        ApiError::not_found(
            "unknown_execution",
            format!("no execution {}", to.execution),
        )
    })?;
    let taken = core
        .engine
        .take_back_message(&to.execution, &run.folder, &to.agent, message)?;
    core.forget_settled(&to.execution);
    Ok(taken)
}

/// Takes the message `sent` out of its mailbox. `false`: it was read.
///
/// The other answers it carries are still to give: they are marked so before it goes, for their
/// removal is not the human's. `but`: the answer that is replaced, or taken from the conversation.
pub(super) fn withdraw(
    core: &Core,
    task: &TaskId,
    state: &TaskState,
    but: Option<(&str, &str)>,
    sent: &SentAnswer,
) -> ApiResult<bool> {
    for (name, _, asked, answer) in answers(state) {
        let id = asked.question.id.as_str();
        let carried = answer.sent.as_ref().filter(|other| {
            let same = other.to == sent.to && other.message == sent.message;
            same && other.status == AnswerDelivery::Waiting && !other.moving
        });
        if let Some(carried) = carried.filter(|_| but != Some((name.as_str(), id))) {
            let moving = DocumentAnswerDelivery {
                document: name.clone(),
                question: id.to_owned(),
                to: carried.to.clone(),
                message: carried.message.clone(),
                status: AnswerDelivery::Waiting,
                moving: true,
            };
            core.append_task(task, TaskEvent::DocumentAnswerDelivery(moving))?;
        }
    }
    leaves(core, task, sent)
}

fn leaves(core: &Core, task: &TaskId, sent: &SentAnswer) -> ApiResult<bool> {
    if sent.moving {
        // A stop may have come after it was taken out.
        let journal = core.task(task)?.folder.run_events(&sent.to.execution);
        let events = honeypot_store::read_from(journal, 1)?;
        if delivery_of(&events, &sent.message) == Some(AnswerDelivery::Removed) {
            return Ok(true);
        }
    }
    take_back(core, &sent.to, &sent.message)
}

const ONE: &str = "The user answers the question `";
const SEVERAL: &str = "The user gives several answers. Read them all before you go on.";

/// An answer as its agent reads it. Always the same for the same answer: after a stop, it is
/// how the message that was sent is recognised.
pub(super) fn words(document: &str, asked: &QuestionRecord) -> Option<String> {
    let question = &asked.question;
    let answer = asked.answer_words()?;
    Some(format!(
        "{ONE}{}` of the document `{document}` ({}):\n\n{answer}",
        question.id, question.text
    ))
}

/// The message that carries these [`words`].
pub(super) fn in_one_message(answers: &[String]) -> String {
    match answers {
        [one] => one.clone(),
        several => format!("{SEVERAL}\n\n{}", several.join("\n\n")),
    }
}

/// Whether a message made by [`in_one_message`] holds these [`words`], whole.
fn carries(text: &str, words: &str) -> bool {
    let whole = |at: usize| {
        let rest = &text[at + words.len()..];
        rest.is_empty() || rest.starts_with(&format!("\n\n{ONE}"))
    };
    text == words || text.starts_with(SEVERAL) && text.match_indices(words).any(|(at, _)| whole(at))
}

/// Every answer of the task, with its document and its question.
pub(super) fn answers(
    state: &TaskState,
) -> impl Iterator<Item = (&String, &DocumentRecord, &QuestionRecord, &AnswerRecord)> {
    state.documents.iter().flat_map(|(name, record)| {
        let asked = record.questions.iter();
        asked.filter_map(move |q| Some((name, record, q, q.answer.as_ref()?)))
    })
}

/// No agent has it, and the human did not take it back.
pub(super) fn is_unsettled(answer: &AnswerRecord) -> bool {
    let sent = answer.sent.as_ref();
    sent.is_none_or(|s| s.status == AnswerDelivery::Waiting)
}

fn is_carried(state: &TaskState, message: &str) -> bool {
    answers(state).any(|(_, _, _, answer)| {
        let sent = answer.sent.as_ref();
        sent.is_some_and(|s| s.status == AnswerDelivery::Waiting && s.message == message)
    })
}

/// Refuses to rewrite a message that carries an answer: the document would show another one.
pub(in crate::api) fn check_no_answer(
    core: &Core,
    execution: &ExecutionId,
    message: &str,
) -> ApiResult<()> {
    let run = core.exec_ref(execution);
    let task = run.and_then(|run| core.task(&run.task).ok());
    match task.is_some_and(|task| task.read(|state| is_carried(state, message))) {
        true => Err(ApiError::conflict(
            "answer_message",
            "this message answers a question of a document: change the answer there",
        )),
        false => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// What became of them
// ---------------------------------------------------------------------------

type Journal = Vec<EventEnvelope<ExecutionEvent>>;

/// Brings the task up to date with the journals of its runs: which answers were given in the
/// conversation, which were sent, which were read. `stopped`: the messages a stopped turn gave
/// back, that wait again.
pub(super) fn look(core: &Core, task: &TaskId, stopped: &[String]) -> ApiResult<()> {
    asked_twice::settle(core, task)?;
    let runtime = core.task(task)?;
    let state = runtime.state();
    // Each journal is read once, however many answers went to its run.
    let journals: RefCell<HashMap<ExecutionId, Rc<Journal>>> = RefCell::default();
    let read = |run: &ExecutionId| -> ApiResult<Rc<Journal>> {
        if let Some(known) = journals.borrow().get(run) {
            return Ok(Rc::clone(known));
        }
        let events = honeypot_store::read_from(runtime.folder.run_events(run), 1)?;
        let events = Rc::new(events);
        (journals.borrow_mut()).insert(run.clone(), Rc::clone(&events));
        Ok(events)
    };
    // The message that carries an answer nobody noted.
    let unnoted = |name: &str, asked: &QuestionRecord, since: Timestamp| -> ApiResult<_> {
        let runs = state.record.iter().flat_map(|r| &r.executions);
        let text = words(name, asked).unwrap_or_default();
        for run in runs {
            let events = read(&run.execution)?;
            let Some((agent, message)) = sent_since(&events, &text, since) else {
                continue;
            };
            let to = AgentRef {
                execution: run.execution.clone(),
                agent,
            };
            return Ok(delivery_of(&events, &message).map(|status| (to, message, status)));
        }
        Ok(None)
    };
    let mut news = Vec::new();
    for (name, _, asked, answer) in answers(&state) {
        let found = match &answer.sent {
            Some(sent)
                if sent.status == AnswerDelivery::Waiting || stopped.contains(&sent.message) =>
            {
                let status = delivery_of(&read(&sent.to.execution)?, &sent.message);
                match status {
                    // Taken out for another agent, which may have it: it is still to give.
                    Some(AnswerDelivery::Removed) if sent.moving => unnoted(name, asked, sent.at)?,
                    status => status
                        .filter(|status| *status != sent.status)
                        .map(|status| (sent.to.clone(), sent.message.clone(), status)),
                }
            }
            Some(_) => None,
            None => unnoted(name, asked, answer.at)?,
        };
        if let Some((to, message, status)) = found {
            news.push(DocumentAnswerDelivery {
                document: name.clone(),
                question: asked.question.id.clone(),
                to,
                message,
                status,
                moving: false,
            });
        }
    }
    for delivery in news {
        core.append_task(task, TaskEvent::DocumentAnswerDelivery(delivery))?;
    }
    Ok(())
}

/// The message of the human that carries these words, written since then.
fn sent_since(
    events: &[EventEnvelope<ExecutionEvent>],
    words: &str,
    since: Timestamp,
) -> Option<(String, String)> {
    events.iter().find_map(|e| match &e.event {
        ExecutionEvent::HumanMessage {
            agent,
            id,
            text,
            by: Actor::Human,
            ..
        } if carries(text, words) && e.ts >= since => Some((agent.clone(), id.clone())),
        _ => None,
    })
}

pub(super) fn delivery_of(
    events: &[EventEnvelope<ExecutionEvent>],
    id: &str,
) -> Option<AnswerDelivery> {
    let mut status = None;
    for e in events {
        match &e.event {
            ExecutionEvent::HumanMessage {
                id: sent, delivery, ..
            } if sent == id => {
                status = Some(match delivery {
                    MessageDelivery::Immediate => AnswerDelivery::Delivered,
                    MessageDelivery::NextTurn => AnswerDelivery::Waiting,
                });
            }
            ExecutionEvent::HumanMessageDelivered { message, .. } if message == id => {
                status = Some(AnswerDelivery::Delivered);
            }
            ExecutionEvent::HumanMessageRemoved { message, .. } if message == id => {
                status = Some(AnswerDelivery::Removed);
            }
            ExecutionEvent::AgentTurnStopped { waiting, .. }
                if waiting.iter().any(|message| message == id) =>
            {
                status = Some(AnswerDelivery::Waiting);
            }
            _ => {}
        }
    }
    status
}

// ---------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------

/// The document and the question of an answer, with its [`words`].
pub(super) type Carried = (String, String, String);

/// Sends the answers nobody has to the agents that work now: one message for all those that go to
/// the same one. [`look`] comes first.
pub(super) fn send_kept(core: &Core, task: &TaskId) -> ApiResult<()> {
    let state = core.task(task)?.state();
    let Some(record) = &state.record else {
        return Ok(());
    };
    // Read once: which agent sits where does not depend on the question.
    let live = at_work(core, record);
    if live.is_empty() {
        return Ok(());
    }
    let mut groups: Vec<(Vec<AgentRef>, Vec<Carried>)> = Vec::new();
    // The messages taken out of their mailbox, each once, and whether nobody had read them.
    let mut out: HashMap<&str, bool> = HashMap::new();
    for (name, document, asked, answer) in answers(&state).filter(|(.., a)| is_unsettled(a)) {
        // It waits for an agent that is still there.
        let stays = |s: &SentAnswer| !s.moving && is_live(core, &s.to);
        if answer.sent.as_ref().is_some_and(stays) {
            continue;
        }
        let takers = takers(core, task, record, document, asked, &live);
        let Some(text) = words(name, asked).filter(|_| !takers.is_empty()) else {
            continue;
        };
        // Its agent left before it read it, and may come back: it must not get it too.
        if let Some(sent) = &answer.sent {
            let unread = match out.get(sent.message.as_str()) {
                Some(unread) => *unread,
                None => {
                    let unread = withdraw(core, task, &state, None, sent)?;
                    out.insert(&sent.message, unread);
                    unread
                }
            };
            if !unread {
                continue;
            }
        }
        let carried = (name.clone(), asked.question.id.clone(), text);
        match groups.iter_mut().find(|(to, _)| *to == takers) {
            Some((_, group)) => group.push(carried),
            None => groups.push((takers, vec![carried])),
        }
    }
    for (takers, group) in groups {
        let message = UserMessage::text(message_of(&group));
        for to in takers {
            let sent = core
                .engine
                .send_message(&to.execution, &to.agent, message.clone(), true);
            match sent {
                Ok(sent) => {
                    note_sent(core, task, &to, &sent, &group)?;
                    break;
                }
                Err(e) => {
                    tracing::debug!(agent = %to.agent, error = %e, "an answer finds nobody");
                }
            }
        }
    }
    Ok(())
}

pub(super) fn message_of(group: &[Carried]) -> String {
    let texts: Vec<String> = group.iter().map(|(.., text)| text.clone()).collect();
    in_one_message(&texts)
}

/// Journals that the message `sent` carries these answers to `to`.
pub(super) fn note_sent(
    core: &Core,
    task: &TaskId,
    to: &AgentRef,
    sent: &SentMessage,
    group: &[Carried],
) -> ApiResult<()> {
    for (document, question, _) in group {
        let delivery = DocumentAnswerDelivery {
            document: document.clone(),
            question: question.clone(),
            to: to.clone(),
            message: sent.id.clone(),
            status: match sent.delivery {
                MessageDelivery::Immediate => AnswerDelivery::Delivered,
                MessageDelivery::NextTurn => AnswerDelivery::Waiting,
            },
            moving: false,
        };
        core.append_task(task, TaskEvent::DocumentAnswerDelivery(delivery))?;
    }
    Ok(())
}

/// The agents that can read a message now; `true`: it is in charge of its run.
pub(super) fn at_work(core: &Core, record: &TaskRecord) -> BTreeMap<AgentRef, bool> {
    reachable(core, record)
        .into_iter()
        .map(|(_, agent, info)| (agent, info.parent.is_none()))
        .collect()
}

/// The agents that may take the answer, the best one first: the author and those above it, then
/// whoever is in charge of the same run, or of a run the human started after the question. Never
/// a variant that worked beside it: it does not know the document.
pub(super) fn takers(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    document: &DocumentRecord,
    asked: &QuestionRecord,
    live: &BTreeMap<AgentRef, bool>,
) -> Vec<AgentRef> {
    let asking = document
        .versions
        .iter()
        .find(|v| v.version == asked.version);
    let authors = [
        asking.and_then(|v| v.by.agent()),
        document.updated_by.agent(),
        document.author.agent(),
    ];
    let mut takers: Vec<AgentRef> = Vec::new();
    let lines = authors.into_iter().flatten();
    for agent in lines.flat_map(|agent| line_of(core, task, agent)) {
        if live.contains_key(&agent) && !takers.contains(&agent) {
            takers.push(agent);
        }
    }
    let of_run = asking.and_then(|v| v.execution.as_ref());
    let carries_on = |run: &ExecutionId| {
        let later = |run| {
            let run = record.execution(run);
            run.is_some_and(|r| r.origin.is_none() && r.created_at > asked.asked_at)
        };
        Some(run) == of_run || later(run)
    };
    for (agent, _) in live.iter().filter(|(_, in_charge)| **in_charge) {
        if carries_on(&agent.execution) && !takers.contains(agent) {
            takers.push(agent.clone());
        }
    }
    takers
}

// ---------------------------------------------------------------------------
// When
// ---------------------------------------------------------------------------

/// At service start, before any agent works.
pub(crate) fn look_all(core: &Core) {
    let deleting = core.deleting_tasks();
    for id in core.board().tasks.keys().filter(|t| !deleting.contains(*t)) {
        let Ok(task) = core.task(id) else { continue };
        let unsettled = |state: &TaskState| answers(state).any(|(.., a)| is_unsettled(a));
        if task.read(|state| unsettled(state) || asked_twice::is_open(state))
            && let Err(e) = look(core, id, &[])
        {
            tracing::error!(task = %id, error = %e.message, "cannot tell which answers were sent");
        }
    }
}

/// An agent starts, reads or gives back a message, or leaves.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) {
    let stopped = match event {
        ExecutionEvent::AgentSessionStarted { .. }
        | ExecutionEvent::HumanMessageDelivered { .. }
        | ExecutionEvent::HumanMessageRemoved { .. }
        | ExecutionEvent::HumanAnswered {
            answer: HumanAnswer::Reply { .. },
            by: Actor::Human,
            ..
        } => Vec::new(),
        ExecutionEvent::AgentTurnStopped { waiting, .. } if !waiting.is_empty() => waiting.clone(),
        ExecutionEvent::StatusChanged {
            status:
                ExecutionStatus::Succeeded | ExecutionStatus::Failed | ExecutionStatus::Cancelled,
            ..
        } => Vec::new(),
        _ => return,
    };
    let Some(run) = core.exec_ref(execution) else {
        return;
    };
    let Ok(runtime) = core.task(&run.task) else {
        return;
    };
    let said = matches!(event, ExecutionEvent::HumanAnswered { .. });
    // Without the gate: an answer is journaled before it is sent, so none is missed.
    let concerned = runtime.read(|state| {
        let said = said && asked_twice::is_open(state);
        said || answers(state).any(|(.., answer)| {
            let given_back = |s: &SentAnswer| stopped.contains(&s.message);
            is_unsettled(answer) || answer.sent.as_ref().is_some_and(given_back)
        })
    });
    if !concerned {
        return;
    }
    let core = Arc::clone(core);
    tokio::spawn(async move {
        let _gate = runtime.gate.lock().await;
        let task = run.task.clone();
        let settling = tokio::task::spawn_blocking(move || {
            look(&core, &run.task, &stopped)?;
            send_kept(&core, &run.task)
        });
        match settling.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                tracing::warn!(task = %task, error = %e.message, "following the answers");
            }
            Err(e) => tracing::warn!(task = %task, error = %e, "following the answers"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_carries_whole_answers_only() {
        let one = format!("{ONE}q1` of the document `audit` (Remove it?):\n\nYes");
        let longer = format!("{one}, at once");
        let other = format!("{ONE}q2` of the document `audit` (Which budget?):\n\nTwo days");
        assert_eq!(in_one_message(std::slice::from_ref(&one)), one);
        assert!(carries(&one, &one));
        assert!(!carries(&longer, &one));
        let both = in_one_message(&[one.clone(), other.clone()]);
        assert!(carries(&both, &one) && carries(&both, &other));
        let both = in_one_message(&[longer, other]);
        assert!(!carries(&both, &one));
    }
}
