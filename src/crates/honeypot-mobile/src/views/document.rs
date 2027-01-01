//! A document of a task: read, compared, answered, and what the human does with a passage of it.

use axum::http::StatusCode;
use honeypot_client::ClientError;
use honeypot_client::board::DocumentDetail;
use honeypot_client::results::{Made, QuestionAnswer, QuestionReply, ReactionKind, SendAnswers};
use honeypot_core::TaskId;
use honeypot_core::document::AgentRef;
use honeypot_core::projection::ResultTarget;
use honeypot_view::documents::{
    self as model, Compared, ComparedPart, WordChange, compare, comparing, confirmed, gesture_form,
    gestures, header, top_box, version_lines,
};

use super::links::document_text;
use super::logbook::{Known, or_nothing, question_view, questions};
use crate::caller::Pc;
use crate::dto::{
    AnswersBody, CompareView, ComparedView, DocumentView, ExplainedView, GestureKind, GestureView,
    MadeView, OldVersionView, QuestionAnswerBody, ReactBody, ReactedView, SinceReadView,
    TitledText, ToDecideView, VersionLineView, WordChangeView, WordView,
};
use crate::refusal::{Answer, Refusal};

const KINDS: [(ReactionKind, GestureKind); 4] = [
    (ReactionKind::Note, GestureKind::Note),
    (ReactionKind::Ask, GestureKind::Ask),
    (ReactionKind::Review, GestureKind::Review),
    (ReactionKind::Point, GestureKind::Point),
];

/// `version`: `None` for the newest one.
pub(crate) fn view(
    pc: &Pc<'_>,
    id: &TaskId,
    name: &str,
    version: Option<u32>,
) -> Answer<DocumentView> {
    let known = Known::of(pc, id)?;
    let detail = match version {
        Some(version) => pc.document_at(id, name, version)?,
        None => pc.document(id, name)?,
    };
    let versions = or_nothing(pc.document_versions(id, name))?;
    let (newest, shown) = (detail.summary.version, detail.shown_version);
    let is_newest = shown == newest;
    let read = detail.summary.read_version;
    let since = match read.filter(|read| is_newest && *read < newest) {
        Some(read) => {
            let before = or_nothing(pc.document_at(id, name, read).map(Some))?;
            before.map(|before| compare(&before.text, &detail.text))
        }
        None => None,
    };
    let head = header(&detail, &versions, stale(pc, id, &detail)?, false, pc.now);
    let top = top_box(&detail, since.as_ref(), None, false, pc.now).unwrap_or_default();
    let author = &detail.summary.updated_by;
    let gestures = match is_newest {
        true => gestures(author, known.has_agents()),
        false => Vec::new(),
    };
    Ok(DocumentView {
        title: detail.summary.title.clone(),
        text: document_text(id, name, &known.names(), &detail.text),
        version: shown,
        version_label: head.version,
        signed: head.signed,
        stale: head.stale,
        old: head.old.map(|old| OldVersionView {
            text: old.text,
            go: old.go,
        }),
        versions: (version_lines(&versions, &detail, pc.now).into_iter())
            .map(|line| VersionLineView {
                version: line.version,
                title: line.title,
                detail: line.detail,
                shown: line.shown,
            })
            .collect(),
        essential: (top.essential).map(|(title, text)| TitledText { title, text }),
        since: top.since.map(|since| SinceReadView {
            title: since.title,
            from: since.from,
            text: since.text,
            see: since.see,
            version: since.version,
        }),
        decide: match top.decide {
            Some(decide) => Some(known.page(pc, id, |_, waits| {
                // The card of the task page knows when the conversation asks it too.
                let cards = decide.cards.iter().map(|card| {
                    let same =
                        |c: &&model::QuestionCard| c.document == card.document && c.id == card.id;
                    question_view(questions(waits).find(same).unwrap_or(card))
                });
                Ok(ToDecideView {
                    title: decide.title.clone(),
                    left: decide.left.clone(),
                    cards: cards.collect(),
                })
            })?),
            None => None,
        },
        gestures: (gestures.into_iter())
            .map(|gesture| {
                let form = gesture_form(gesture.kind, author);
                GestureView {
                    kind: shown_kind(gesture.kind),
                    label: gesture.label,
                    detail: gesture.detail,
                    title: form.title,
                    placeholder: form.placeholder,
                    send: form.send,
                }
            })
            .collect(),
    })
}

/// The files of code written after this version. Known of the document of the last run only.
fn stale(pc: &Pc<'_>, id: &TaskId, detail: &DocumentDetail) -> Answer<Option<u32>> {
    let target = ResultTarget {
        task: id.clone(),
        execution: None,
        version: None,
    };
    let result = or_nothing(pc.result(&target).map(Some))?;
    let facts = result.map(|result| result.facts);
    Ok(facts
        .filter(|facts| {
            let document = facts.document.as_ref();
            document
                .is_some_and(|d| d.name == detail.summary.name && d.version == detail.shown_version)
        })
        .and_then(|facts| facts.stale))
}

/// The newest version, and what changed since `from`.
fn changes(pc: &Pc<'_>, id: &TaskId, name: &str, from: u32) -> Answer<(DocumentDetail, Compared)> {
    let detail = pc.document(id, name)?;
    if from == 0 || from >= detail.summary.version {
        return Err(Refusal::not_found());
    }
    let before = pc.document_at(id, name, from)?;
    let compared = compare(&before.text, &detail.text);
    Ok((detail, compared))
}

pub(crate) fn compared(pc: &Pc<'_>, id: &TaskId, name: &str, from: u32) -> Answer<CompareView> {
    let (detail, compared) = changes(pc, id, name, from)?;
    let documents = or_nothing(pc.documents(id))?;
    let names: Vec<&str> = documents.iter().map(|d| d.name.as_str()).collect();
    let words = comparing(&detail, from, &compared, None);
    let newest = header(&detail, &[], None, false, pc.now).version;
    let safe = |text: &str| document_text(id, name, &names, text);
    Ok(CompareView {
        version: detail.summary.version,
        document: detail.summary.title.clone(),
        text: format!("{newest}, {}", words.text),
        title: words.title,
        detail: words.detail,
        leave: words.leave,
        parts: (compared.parts.iter())
            .map(|part| match part {
                ComparedPart::Same { label, text } => ComparedView::Same {
                    label: label.clone(),
                    text: safe(text),
                },
                ComparedPart::Heading(text) => ComparedView::Heading { text: safe(text) },
                ComparedPart::Added(text) => ComparedView::Added { text: safe(text) },
                ComparedPart::Removed(text) => ComparedView::Removed { text: safe(text) },
                ComparedPart::Changed { words, .. } => ComparedView::Changed {
                    words: (words.iter())
                        .map(|piece| WordView {
                            change: match piece.change {
                                WordChange::Same => WordChangeView::Same,
                                WordChange::Added => WordChangeView::Added,
                                WordChange::Removed => WordChangeView::Removed,
                            },
                            text: piece.text.clone(),
                        })
                        .collect(),
                },
            })
            .collect(),
    })
}

/// Has the concierge say what changed. Off, it says nothing: the changes are on the screen.
pub(crate) fn explained(pc: &Pc<'_>, id: &TaskId, name: &str, from: u32) -> Answer<ExplainedView> {
    let (detail, compared) = changes(pc, id, name, from)?;
    let said = or_nothing(pc.explain_versions(id, name, from, detail.summary.version))?;
    let words = comparing(&detail, from, &compared, said.as_deref());
    Ok(ExplainedView {
        version: detail.summary.version,
        detail: words.detail,
        text: words.explained,
    })
}

pub(crate) fn read(pc: &Pc<'_>, id: &TaskId, name: &str, version: u32) -> Answer<()> {
    Ok(pc.mark_read(id, name, version)?)
}

/// One answer: when the agent asks the same in the conversation, the service gives it there too.
pub(crate) fn answer(
    pc: &Pc<'_>,
    id: &TaskId,
    name: &str,
    question: &str,
    body: QuestionAnswerBody,
) -> Answer<()> {
    let reply = reply_to(&pc.document(id, name)?, question, &body)?;
    let asked = (question, body.mark.as_deref());
    pc.answer_question_from(&pc.device, id, name, asked, &reply)?;
    Ok(())
}

/// Several answers at once, in one message. Each one is for the question the human read, or none
/// leaves.
pub(crate) fn answer_all(pc: &Pc<'_>, id: &TaskId, body: AnswersBody) -> Answer<()> {
    let mut answers = Vec::new();
    for given in body.answers {
        let (document, question) = (given.document, given.question);
        let body = QuestionAnswerBody {
            option: given.option,
            text: given.text,
            mark: given.mark,
        };
        let (option, text) = match reply_to(&pc.document(id, &document)?, &question, &body)? {
            QuestionReply::Option(option) => (Some(option), None),
            QuestionReply::Text(text) => (None, Some(text)),
        };
        answers.push(QuestionAnswer {
            document,
            question,
            option,
            text,
            mark: body.mark,
        });
    }
    pc.send_answers_from(&pc.device, id, &SendAnswers { answers })?;
    Ok(())
}

fn reply_to(
    detail: &DocumentDetail,
    question: &str,
    body: &QuestionAnswerBody,
) -> Answer<QuestionReply> {
    let refused = |code| Refusal::new(StatusCode::BAD_REQUEST, code);
    let asked = (detail.questions.iter())
        .find(|asked| asked.question.id == question)
        .ok_or_else(Refusal::not_found)?;
    // The words of a choice are those of the question the human read: never those of another one.
    if asked.mark.is_some() && body.mark != asked.mark {
        let code = "question_changed".to_owned();
        let message = String::new();
        return Err(ClientError::Api { code, message }.into());
    }
    let written = body.text.as_deref().map(str::trim);
    match (&body.option, written) {
        (Some(option), None) if asked.question.option(option).is_none() => {
            Err(refused("not_a_choice"))
        }
        (Some(option), None) => Ok(QuestionReply::Option(option.clone())),
        (None, Some("") | None) => Err(refused("words_needed")),
        (None, Some(text)) => Ok(QuestionReply::Text(text.to_owned())),
        (Some(_), Some(_)) => Err(Refusal::bad_request()),
    }
}

pub(crate) fn react(pc: &Pc<'_>, id: &TaskId, name: &str, body: &ReactBody) -> Answer<ReactedView> {
    let kind = KINDS.iter().find(|(_, kind)| *kind == body.kind);
    let kind = kind
        .map(|(kind, _)| *kind)
        .ok_or_else(Refusal::bad_request)?;
    let reaction = model::reaction(kind, body.version, &body.quote, &body.text)
        .map_err(|why| Refusal::said(StatusCode::BAD_REQUEST, "bad_reaction", why))?;
    pc.document(id, name)?;
    let done = confirmed(kind, &pc.react(id, name, &reaction)?);
    Ok(ReactedView {
        text: done.text,
        undo: done.undo,
        undone: done.undone,
        made: match done.made {
            Made::Note { id } => MadeView::Note { id },
            Made::Message { to, id } => MadeView::Message {
                execution: to.execution.to_string(),
                agent: to.agent,
                id,
            },
            Made::Point { id } => MadeView::Point { id },
        },
    })
}

pub(crate) fn undo(pc: &Pc<'_>, id: &TaskId, made: MadeView) -> Answer<()> {
    let made = match made {
        MadeView::Note { id } => Made::Note { id },
        MadeView::Message {
            execution,
            agent,
            id,
        } => Made::Message {
            to: AgentRef {
                execution: execution.as_str().into(),
                agent,
            },
            id,
        },
        MadeView::Point { id } => Made::Point { id },
    };
    Ok(pc.undo_reaction(id, &made)?)
}

fn shown_kind(kind: ReactionKind) -> GestureKind {
    let known = KINDS.iter().find(|(known, _)| *known == kind);
    known.map_or(GestureKind::Note, |(_, shown)| *shown)
}
