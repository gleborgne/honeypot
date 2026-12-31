//! The correction of a card of the logbook, by the human or by the concierge.

use axum::http::StatusCode;
use honeypot_core::TaskId;
use honeypot_core::batch::BatchId;
use honeypot_i18n::tr;
use honeypot_view::thread::{NoteDraft, NotePart};

use super::labelled;
use super::logbook::Known;
use crate::caller::Pc;
use crate::dto::{KeptQuestionView, KeptQuestionsView, NoteBody, NoteDraftView, NoteFieldView};
use crate::refusal::{Answer, Refusal};

/// The card as it is now, and whether it is the newest one.
fn present(pc: &Pc<'_>, task: &TaskId, batch: &BatchId) -> Answer<(NoteDraft, bool)> {
    Known::of(pc, task)?.page(pc, task, |page, _| {
        let entries = &page.logbook.entries;
        let entry = entries.iter().find(|entry| entry.batch == *batch);
        let entry = entry.ok_or_else(Refusal::not_found)?;
        let latest = entries.last().is_some_and(|last| last.batch == *batch);
        Ok((NoteDraft::of(entry, page), latest))
    })
}

pub(crate) fn draft(pc: &Pc<'_>, task: &TaskId, batch: &BatchId) -> Answer<NoteDraftView> {
    let (draft, latest) = present(pc, task, batch)?;
    // What the human edits is shown as it is: it is written back.
    let field = |part: NotePart, text| NoteFieldView {
        label: part.label(),
        text,
    };
    let questions: Vec<_> = (draft.decide.into_iter())
        .map(|kept| KeptQuestionView {
            text: kept.text,
            why: kept.why,
        })
        .collect();
    Ok(NoteDraftView {
        done: field(NotePart::Done, draft.done),
        left: field(NotePart::Left, draft.left),
        now: latest.then(|| field(NotePart::Now, draft.now)),
        decide: (!questions.is_empty()).then(|| KeptQuestionsView {
            label: tr("ui.logbook.part.decide"),
            questions,
        }),
        save: tr("ui.logbook.save"),
    })
}

pub(crate) fn write(pc: &Pc<'_>, task: &TaskId, batch: &BatchId, body: NoteBody) -> Answer<()> {
    // The questions are those of the card, never those of the phone.
    let (before, _) = present(pc, task, batch)?;
    let draft = NoteDraft {
        done: body.done,
        left: body.left,
        now: body.now.unwrap_or(before.now),
        decide: before.decide,
    };
    let note = draft.note().map_err(|fault| {
        let why = labelled(&fault.part().label(), &fault.words());
        Refusal::said(StatusCode::BAD_REQUEST, "bad_note", why)
    })?;
    pc.write_note(task, batch, &note)?;
    Ok(())
}

pub(crate) fn redo(pc: &Pc<'_>, task: &TaskId, batch: &BatchId, erase: bool) -> Answer<()> {
    pc.redo_note(task, batch, erase)?;
    Ok(())
}
