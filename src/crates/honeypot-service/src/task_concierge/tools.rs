//! The tools of the concierge of a task, and the checks on what it sends.

use crate::api::{document_part, document_text, thread_of};
use crate::concierge::{self, excerpt};
use crate::core::{Core, lock};
use crate::error::ApiError;
use honeypot_core::projection::{PendingKind, TaskRecord, lanes};
use honeypot_core::{
    AgentRunStatus, AnswerSource, ExecutionEvent, HumanRequestKind, RequestId, SourceKind, TaskId,
};
use honeypot_engine::ConciergeToolError;
use serde_json::{Value, json};

use super::{
    Desk, MAX_ACTIONS, MAX_RESULT_CHARS, MAX_TEXT_BYTES, MIN_QUOTE_CHARS, News, WAKE_PREFIX, Wake,
    agent_named, human_texts, messages::By, release, say, settle,
};

pub fn is_wake(wake: &str) -> bool {
    wake.starts_with(WAKE_PREFIX)
}

fn failed(e: &ApiError) -> ConciergeToolError {
    ConciergeToolError::Failed(e.message.clone())
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, ConciergeToolError> {
    let value = args[name].as_str().map(str::trim).unwrap_or_default();
    if value.is_empty() {
        return Err(ConciergeToolError::Invalid(format!("{name} is required")));
    }
    Ok(value)
}

fn text_arg(args: &Value) -> Result<String, ConciergeToolError> {
    let text = arg(args, "text")?;
    if text.len() > MAX_TEXT_BYTES {
        return Err(ConciergeToolError::Invalid(format!(
            "the text is limited to {MAX_TEXT_BYTES} bytes: make it shorter"
        )));
    }
    Ok(text.to_owned())
}

/// The text without what copying changes: case, spaces, typographic quotes.
fn plain(text: &str) -> String {
    let text = text
        .to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The passage must be in one of the texts, and long enough to mean something. A short answer
/// of the human ("Yes") counts when it is all they wrote.
pub(super) fn check_quote(
    quote: &str,
    texts: &[String],
    of_human: bool,
) -> Result<(), ConciergeToolError> {
    let quote = plain(quote);
    let whole = |text: &String| of_human && plain(text) == quote;
    if quote.is_empty() || (quote.chars().count() < MIN_QUOTE_CHARS && !texts.iter().any(whole)) {
        return Err(ConciergeToolError::Invalid(
            "the quote is too short to prove anything: copy the whole passage".to_owned(),
        ));
    }
    if texts.iter().any(|text| plain(text).contains(&quote)) {
        return Ok(());
    }
    Err(ConciergeToolError::Invalid(
        "this quote is not in the source. Copy it word for word; if nothing written answers the \
         question, use `leave_to_human`"
            .to_owned(),
    ))
}

/// Calls the tool `name` for the wake-up `wake`.
pub fn tool(
    core: &Core,
    wake: &str,
    name: &str,
    args: &Value,
) -> Result<Value, ConciergeToolError> {
    let over = || ConciergeToolError::Invalid("this wake-up is over".to_owned());
    let task = {
        let desks = lock(&core.desks.desks);
        let of = |d: &Desk| d.wake.as_ref().is_some_and(|w| w.id == wake);
        let desk = desks.iter().find(|(_, d)| of(d));
        desk.map(|(task, _)| task.clone()).ok_or_else(over)?
    };
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(over)?;
    match name {
        "edit_summary" => edit_summary(core, &task, wake, args),
        "read_document" => {
            let part = |name: &str| args[name].as_str().filter(|v| !v.trim().is_empty());
            document_part(core, &task, part("name"), part("section"), part("item"))
                .map_err(|e| failed(&e))
        }
        "read_result" => read_result(core, record, arg(args, "agent_id")?),
        "notebook_write" => {
            let runtime = core.task(&task).map_err(|e| failed(&e))?;
            concierge::write_notebook(
                &runtime.folder.concierge_notebook(),
                args["content"].as_str().unwrap_or_default(),
            )
        }
        "message_agent" => message_agent(core, &task, record, args),
        "answer_question" => answer_question(core, &task, record, args),
        "leave_to_human" => {
            let request = labelled(core, &task, arg(args, "question")?)?;
            release(core, &task, &[request]);
            Ok(json!({ "ok": true }))
        }
        "reply" => {
            let text = text_arg(args)?;
            handling(core, &task, args, By::Reply, || {
                say(core, &task, text).map_err(|e| failed(&e))
            })
        }
        other => Err(ConciergeToolError::NotFound(format!("tool {other}"))),
    }
}

/// A single writer per task, sharing the lock used by document publication. A conflict
/// returns the new basis once. The second conflict leaves the last edition intact.
fn edit_summary(
    core: &Core,
    task: &TaskId,
    id: &str,
    args: &Value,
) -> Result<Value, ConciergeToolError> {
    let edit: honeypot_core::edition::Edit = serde_json::from_value(args.clone())
        .map_err(|e| ConciergeToolError::Invalid(e.to_string()))?;
    let runtime = core.task(task).map_err(|e| failed(&e))?;
    let _documents = lock(&runtime.documents);
    let mut desks = lock(&core.desks.desks);
    let wake = desks
        .get_mut(task)
        .and_then(|desk| desk.wake.as_mut())
        .filter(|w| w.id == id && w.edits < 2)
        .ok_or_else(|| ConciergeToolError::Invalid("no further edits in this wake-up".into()))?;
    let next = runtime.read(|state| {
        state.edition.edit(edit, |name, version, item| {
            state.documents.get(name).is_some_and(|doc| {
                doc.version == version && item.is_none_or(|id| doc.items.iter().any(|i| i.id == id))
            })
        })
    });
    let next = match next {
        Ok(next) => next,
        Err(reason @ ("revision conflict" | "unknown, duplicate or outdated source")) => {
            wake.edits += 1;
            return Ok(runtime.read(|s|json!({"conflict":reason,"retry":wake.edits==1,"edition":s.edition,
                "versions":s.documents.iter().map(|(n,d)| (n,d.version)).collect::<std::collections::BTreeMap<_,_>>() })));
        }
        Err(reason) => return Err(ConciergeToolError::Invalid(reason.into())),
    };
    wake.edits = 2;
    let revision = next.revision;
    drop(desks);
    core.append_task(task, honeypot_core::TaskEvent::SummaryEdited(next))
        .map_err(|e| failed(&e))?;
    Ok(json!({"revision":revision}))
}

/// Takes one of the actions of the wake-up.
fn count_action(wake: Option<&mut Wake>) -> Result<&mut Wake, ConciergeToolError> {
    let Some(wake) = wake.filter(|w| w.actions < MAX_ACTIONS) else {
        return Err(ConciergeToolError::Failed(
            "too many messages in one wake-up: stop here".to_owned(),
        ));
    };
    wake.actions += 1;
    Ok(wake)
}

/// Sends something about messages of the human, then writes down what became of them. All
/// under the lock: a wake-up that ends meanwhile sees each message as handled or as left, and
/// no message goes twice.
fn handling(
    core: &Core,
    task: &TaskId,
    args: &Value,
    by: By,
    send: impl FnOnce() -> Result<(), ConciergeToolError>,
) -> Result<Value, ConciergeToolError> {
    let names: Option<Vec<String>> = serde_json::from_value(args["messages"].clone())
        .map_err(|e| ConciergeToolError::Invalid(format!("messages: {e}")))?;
    let mut desks = lock(&core.desks.desks);
    let wake = desks.get_mut(task).and_then(|d| d.wake.as_mut());
    let wake = wake.ok_or_else(|| ConciergeToolError::Invalid("this wake-up is over".into()))?;
    let which = wake
        .messages
        .named(names.as_deref(), wake.news.len() == 1)
        .map_err(ConciergeToolError::Invalid)?;
    let wake = count_action(Some(wake))?;
    match send() {
        Ok(()) => {
            for id in wake.messages.done(&which, by) {
                settle(core, task, id);
            }
            Ok(json!({ "ok": true }))
        }
        Err(e) => {
            if by == By::Forward {
                wake.messages.refused(&which);
            }
            Err(e)
        }
    }
}

fn labelled(core: &Core, task: &TaskId, label: &str) -> Result<RequestId, ConciergeToolError> {
    let desks = lock(&core.desks.desks);
    let wake = desks.get(task).and_then(|d| d.wake.as_ref());
    wake.and_then(|w| w.labels.get(&label.to_uppercase()))
        .cloned()
        .ok_or_else(|| {
            ConciergeToolError::NotFound(format!("question {label:?}: use a name of the news (Q1)"))
        })
}

pub(super) fn read_result(
    core: &Core,
    record: &TaskRecord,
    name: &str,
) -> Result<Value, ConciergeToolError> {
    let agent = agent_named(core, record, name)?;
    let exec = core
        .exec_ref(&agent.execution)
        .ok_or_else(|| ConciergeToolError::NotFound(format!("the run of {name}")))?;
    let events =
        honeypot_store::read_from::<ExecutionEvent>(exec.folder.run_events(&agent.execution), 1)
            .map_err(|e| ConciergeToolError::Failed(e.to_string()))?;
    let lane = lanes(&events)
        .into_iter()
        .find(|l| l.id == agent.agent)
        .ok_or_else(|| ConciergeToolError::NotFound(format!("agent {name:?}")))?;
    // What an agent says while it works is not a result.
    let ended = matches!(
        lane.status,
        AgentRunStatus::Succeeded | AgentRunStatus::Failed
    );
    let last = events.iter().rev().find_map(|e| match &e.event {
        ExecutionEvent::AgentMessage {
            agent: from, text, ..
        } if *from == agent.agent && !text.trim().is_empty() => Some(text),
        _ => None,
    });
    Ok(json!({
        "agent": name,
        "status": lane.status,
        "result": last.filter(|_| ended).map(|t| excerpt(t, MAX_RESULT_CHARS)),
    }))
}

pub(super) fn message_agent(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    args: &Value,
) -> Result<Value, ConciergeToolError> {
    let name = arg(args, "agent")?;
    let agent = agent_named(core, record, name)?;
    let text = text_arg(args)?;
    {
        let desks = lock(&core.desks.desks);
        let wake = desks.get(task).and_then(|d| d.wake.as_ref());
        if wake.is_some_and(|w| w.news.iter().all(|n| matches!(n, News::Stuck { .. }))) {
            return Err(ConciergeToolError::Invalid(
                "nobody asked to write to an agent: explain the situation with `reply`".to_owned(),
            ));
        }
    }
    let asks = core.engine.state(&agent.execution).is_some_and(|s| {
        s.pending.values().any(|p| {
            matches!(&p.kind, PendingKind::Human { kind: HumanRequestKind::AskHuman, agent: Some(a), .. } if *a == agent.agent)
        })
    });
    if asks {
        return Err(ConciergeToolError::Invalid(format!(
            "{name} waits for the answer to its question and reads nothing else: use \
             `answer_question` or `leave_to_human`"
        )));
    }
    handling(core, task, args, By::Forward, || {
        core.engine
            .send_concierge_message(&agent.execution, &agent.agent, text)
            .map(|_| ())
            .map_err(|e| ConciergeToolError::Failed(e.to_string()))
    })
}

pub(super) fn answer_question(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    args: &Value,
) -> Result<Value, ConciergeToolError> {
    let label = arg(args, "question")?;
    let request = labelled(core, task, label)?;
    let text = text_arg(args)?;
    let quote = arg(args, "quote")?;
    let (from, document, texts) = match arg(args, "source")? {
        "description" => {
            let mut texts = vec![record.title.clone(), record.description.clone()];
            texts.extend(record.success_criteria.iter().cloned());
            (SourceKind::Description, None, texts)
        }
        "document" => {
            let name = arg(args, "document")?;
            let (name, text) = document_text(core, task, name).map_err(|e| failed(&e))?;
            (SourceKind::Document, Some(name), vec![text])
        }
        "human" => {
            let thread = thread_of(core, task, record).map_err(|e| failed(&e))?;
            (SourceKind::Human, None, human_texts(&thread))
        }
        other => {
            return Err(ConciergeToolError::Invalid(format!(
                "source {other:?}: use `description`, `document` or `human`"
            )));
        }
    };
    check_quote(quote, &texts, from == SourceKind::Human)?;
    // Under the lock: either the concierge answers, or the human has the question.
    let mut desks = lock(&core.desks.desks);
    count_action(desks.get_mut(task).and_then(|d| d.wake.as_mut()))?;
    let question = desks
        .get_mut(task)
        .and_then(|d| d.questions.get_mut(&request))
        .filter(|q| q.held_until.is_some())
        .ok_or_else(|| {
            ConciergeToolError::Invalid(format!("the user has {label} now: leave it"))
        })?;
    core.engine
        .answer_for_human(
            &question.execution,
            &request,
            text,
            AnswerSource {
                from,
                document,
                quote: quote.to_owned(),
            },
        )
        .map_err(|e| ConciergeToolError::Failed(e.to_string()))?;
    question.held_until = None;
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(quote: &str, text: &str, of_human: bool) -> bool {
        check_quote(quote, &[text.to_owned()], of_human).is_ok()
    }

    #[test]
    fn a_quote_must_be_written_in_the_source() {
        let text = "Drop IE11.\nKeep   the “old” URLs; it’s in the contract.";
        assert!(quote("keep the \"old\" urls; it's in", text, false));
        assert!(!quote("keep the new URLs", text, false));
        // Too little to prove anything.
        assert!(!quote("IE11", text, false));
        assert!(!quote("  ", text, true));
    }

    #[test]
    fn a_short_answer_of_the_human_counts_when_it_is_all_they_wrote() {
        assert!(quote("yes", "Yes", true));
        assert!(!quote("yes", "Yes, but only on mobile", true));
        assert!(!quote("yes", "Yes", false));
    }
}
