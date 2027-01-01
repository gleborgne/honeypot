//! What the documents ask the human to try: which ones a version may declare, the list over all
//! the tasks, and the answers. What is wrong becomes a point of the task.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_api::tries::{AnswerTry, OpenTry, TryAnswered};
use honeypot_core::event::MAX_TRIES;
use honeypot_core::projection::TaskState;
use honeypot_core::{
    DocumentRecord, DocumentTry, DocumentTryAnswered, TaskEvent, TaskId, TryRecord, TryVerdict,
};

use super::questions::{check_id, check_words};
use super::{clean, document, name_of, with_documents};
use crate::AppState;
use crate::api::{ApiJson, points, task_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

const MAX_TEXT_CHARS: usize = 300;
const MAX_NOTE_CHARS: usize = 4000;

pub fn routes() -> Router<AppState> {
    Router::new().route("/tries", get(list)).route(
        "/tasks/{task}/documents/{name}/tries/{id}/answer",
        post(answer),
    )
}

/// Those of `record` nobody answered yet.
pub(super) fn tries_left(record: &DocumentRecord) -> Vec<DocumentTry> {
    record.open_tries().map(|t| t.what.clone()).collect()
}

/// Declaring `asked` would change nothing.
pub(super) fn same_tries(record: &DocumentRecord, asked: &[DocumentTry]) -> bool {
    let known = |t: &DocumentTry| record.try_named(&t.id).is_some_and(|k| k.what == *t);
    let declared = |k: &TryRecord| asked.iter().any(|t| t.id == k.what.id);
    asked.iter().all(known) && record.open_tries().all(declared)
}

/// The tries an agent declares, as journaled.
pub(super) fn checked_tries(asked: Vec<DocumentTry>) -> ApiResult<Vec<DocumentTry>> {
    let invalid = |message: String| ApiError::invalid("invalid_document", message);
    if asked.len() > MAX_TRIES {
        return Err(invalid(format!(
            "{} tries: {MAX_TRIES} at most, keep those only the user can do",
            asked.len()
        )));
    }
    let mut ids = BTreeSet::new();
    let mut out = Vec::new();
    for asked in asked {
        let asked = DocumentTry {
            id: asked.id.trim().to_owned(),
            place: asked.place,
            text: asked.text.trim().to_owned(),
        };
        check_id(&asked.id)
            .and_then(|()| check_words("its text", &asked.text, MAX_TEXT_CHARS))
            .map_err(|why| invalid(format!("the try {:?}: {why}", asked.id)))?;
        if !ids.insert(asked.id.clone()) {
            return Err(invalid(format!("two tries have the id {}", asked.id)));
        }
        out.push(asked);
    }
    Ok(out)
}

/// `GET /tries`: the open ones of every task, closed tasks too, the last asked first.
async fn list(State(state): State<AppState>) -> Json<Vec<OpenTry>> {
    let core = &state.core;
    let mut all = Vec::new();
    for task in core.board().tasks.keys() {
        // Deleted meanwhile: it has nothing to try any more.
        if let Ok(runtime) = core.task(task) {
            runtime.read(|state| all.extend(open_of(task, state)));
        }
    }
    all.sort_by(|a, b| {
        let same_moment = || (&a.task, &a.document, &a.id).cmp(&(&b.task, &b.document, &b.id));
        b.asked_at.cmp(&a.asked_at).then_with(same_moment)
    });
    Json(all)
}

fn open_of(task: &TaskId, state: &TaskState) -> Vec<OpenTry> {
    let Some(record) = state.record.as_ref().filter(|_| !state.deleting) else {
        return Vec::new();
    };
    let documents = state.documents.iter();
    documents
        .flat_map(|(name, document)| document.open_tries().map(move |t| (name, t)))
        .map(|(name, t)| OpenTry {
            task: task.clone(),
            task_title: record.title.clone(),
            document: name.clone(),
            id: t.what.id.clone(),
            place: t.what.place,
            text: t.what.text.clone(),
            asked_at: t.asked_at,
        })
        .collect()
}

/// `POST /tasks/{t}/documents/{d}/tries/{id}/answer`.
async fn answer(
    State(state): State<AppState>,
    Path((task, name, id)): Path<(String, String, String)>,
    ApiJson(body): ApiJson<AnswerTry>,
) -> ApiResult<Json<TryAnswered>> {
    let core = Arc::clone(&state.core);
    // It reads the journals of the runs.
    let done = tokio::task::spawn_blocking(move || {
        let task = task_id(task);
        let runtime = core.task(&task)?;
        let _gate = runtime.gate.blocking_lock();
        points::settle(&core, &task)?;
        give(&core, &task, &name_of(&name)?, &id, body)
    });
    done.await.map_err(ApiError::internal)?.map(Json)
}

/// The caller holds the gate of the task, and settled what was on its way.
fn give(
    core: &Core,
    task: &TaskId,
    name: &str,
    id: &str,
    body: AnswerTry,
) -> ApiResult<TryAnswered> {
    let note = clean(body.note).filter(|_| body.verdict == Some(TryVerdict::Ko));
    if let Some(note) = &note {
        check_words("the note", note, MAX_NOTE_CHARS)
            .map_err(|why| ApiError::invalid("invalid_try_answer", why))?;
    }
    // An agent may publish other words while the point is written: nobody can until the end.
    with_documents(core, task, |_, state| {
        let known = document(state, name)?
            .try_named(id)
            .ok_or_else(|| ApiError::not_found("unknown_try", format!("no try {id:?}")))?;
        if body
            .text
            .as_ref()
            .is_some_and(|seen| *seen != known.what.text)
        {
            return Err(ApiError::conflict(
                "try_changed",
                format!("the document does not ask `{id}` in these words any more"),
            ));
        }
        if let Some(before) = &known.answer {
            if body.verdict == Some(before.verdict) && note == before.note {
                return Ok(TryAnswered {
                    point: before.point.and_then(|id| number_of(core, task, id)),
                });
            }
            if let Some(point) = before.point {
                forget_point(core, task, point)?;
            }
        } else if body.verdict.is_none() {
            return Ok(TryAnswered::default());
        }
        let point = match body.verdict {
            Some(TryVerdict::Ko) => {
                let text = point_text(
                    &core.concierge.language(),
                    &known.what.text,
                    note.as_deref(),
                );
                Some(points::add_one(core, task, text, false, None, None)?)
            }
            _ => None,
        };
        let answered = DocumentTryAnswered {
            document: name.to_owned(),
            id: id.to_owned(),
            verdict: body.verdict,
            note,
            point,
        };
        core.append_task(task, TaskEvent::DocumentTryAnswered(answered))?;
        Ok(TryAnswered {
            point: point.and_then(|id| number_of(core, task, id)),
        })
    })
}

fn point_text(language: &str, tried: &str, note: Option<&str>) -> String {
    let title = honeypot_i18n::translate_in(language, "tries.point", &[("text", tried.to_owned())]);
    match note {
        Some(note) => format!("{title}\n\n{note}"),
        None => title,
    }
}

/// The number the human reads.
fn number_of(core: &Core, task: &TaskId, point: u64) -> Option<u32> {
    let board = core.board();
    let point = board.tasks.get(task)?.point(point)?;
    Some(point.number)
}

/// Takes the point back with the answer it came from. One an agent already has, or that the human
/// dealt with, stays: it lives its own life.
fn forget_point(core: &Core, task: &TaskId, point: u64) -> ApiResult<()> {
    let board = core.board();
    let Some(record) = board.tasks.get(task) else {
        return Ok(());
    };
    let free = record
        .point(point)
        .is_some_and(|p| points::can_leave(core, p) && !p.was_received());
    match free {
        true => points::withdraw(core, task, record, point),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::TryPlace;

    fn asked(id: &str, text: &str) -> DocumentTry {
        DocumentTry {
            id: id.into(),
            place: TryPlace::Phone,
            text: text.into(),
        }
    }

    #[test]
    fn tries_are_cleaned_and_bounded() {
        let kept = checked_tries(vec![asked(" t1 ", " Slide ")]).unwrap();
        assert_eq!(kept, [asked("t1", "Slide")]);
        assert!(checked_tries(vec![asked("a/b", "Slide")]).is_err());
        assert!(checked_tries(vec![asked("t1", " ")]).is_err());
        assert!(checked_tries(vec![asked("t1", &"x".repeat(MAX_TEXT_CHARS + 1))]).is_err());
        assert!(checked_tries(vec![asked("t1", "a"), asked("t1", "b")]).is_err());
        let many = (0..=MAX_TRIES).map(|n| asked(&format!("t{n}"), "Slide"));
        assert!(checked_tries(many.collect()).is_err());
    }
}
