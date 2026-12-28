//! What the phone changes on the points. Only a gesture the list offers now is done: the rest
//! answers that the state changed, and the page reads again.

use axum::http::StatusCode;
use honeypot_client::board::BoardTask;
use honeypot_client::points::{Judgement, PointEdit};
use honeypot_client::{ClientError, ClientResult};
use honeypot_core::document::AgentRef;
use honeypot_core::projection::PointView;
use honeypot_core::{PointPlace, PointPromise, RequestId, TaskId};
use honeypot_view::points::{
    self as model, Done, For, Noting, PointDraft, PointGesture, RedoIn, Undoing,
};

use super::point_pictures as pictures;
use super::points::{point_of, private_of, task_of};
use super::review;
use crate::caller::{Pc, is_name};
use crate::dto::*;
use crate::refusal::{Answer, Refusal};

fn changed_meanwhile() -> Refusal {
    Refusal::conflict("state_changed")
}

/// What the screen of the phone offers for this point: the list of the points, or the review whose
/// `request` it sent.
fn offered(
    pc: &Pc<'_>,
    task: &BoardTask,
    point: &PointView,
    request: Option<String>,
) -> Answer<Vec<PointGesture>> {
    match request {
        Some(request) => {
            review::offered(pc, &RequestId::from(request.as_str()), &task.id, point.id)
        }
        None => {
            let gestures = model::gestures(task, point);
            let all = gestures.main.into_iter().chain(gestures.menu);
            Ok(all.map(|gesture| gesture.kind).collect())
        }
    }
}

/// Takes back the pictures of what was refused. When it is not known whether it was written, they
/// stay: what was written may show them.
fn unless_written(pc: &Pc<'_>, task: &BoardTask, files: &[String], error: &ClientError) {
    if error.is_refusal() {
        pictures::discard(pc, task, files);
    }
}

pub(crate) fn note(pc: &Pc<'_>, id: &TaskId, body: NewPointBody) -> Answer<PointDoneView> {
    let task = task_of(pc, id)?;
    let keep = match body.private {
        true => For::Me,
        false => For::Task,
    };
    let mut draft = match body.passage {
        Some(passage) => {
            let known = task.document_names.iter();
            if !known.into_iter().any(|d| d.name == passage.document) {
                return Err(Refusal::not_found());
            }
            let place = PointPlace::Document {
                name: passage.document,
                version: passage.version,
                section: None,
                excerpt: passage.quote,
            };
            PointDraft::at(place, keep)
        }
        None => PointDraft {
            keep,
            ..PointDraft::default()
        },
    };
    draft.text = body.text;
    let files = pictures::store(pc, &task, body.images, 0)?;
    draft.text = pictures::linked(&draft.text, &files);
    let noting = draft.ready(Some(&task)).map_err(|why| {
        pictures::discard(pc, &task, &files);
        Refusal::said(StatusCode::BAD_REQUEST, "empty_point", why)
    })?;
    let has_recipient = pc.points_route(id).ok().flatten().is_some();
    let noted: ClientResult<PointDoneView> = match noting {
        Noting::Shared(new) => pc.new_point(id, &new).map(|new| {
            let mut noted = done(model::noted(&new));
            noted.select = has_recipient.then_some(new.id);
            noted
        }),
        Noting::Private { text, place } => pc
            .add_private_point(id, &text, place.as_ref())
            .map(|new| done(model::noted_private(&new))),
    };
    let noted = noted.inspect_err(|error| unless_written(pc, &task, &files, error))?;
    Ok(noted)
}

pub(crate) fn judge(
    pc: &Pc<'_>,
    id: &TaskId,
    point: u64,
    body: JudgePointBody,
) -> Answer<PointDoneView> {
    let task = task_of(pc, id)?;
    let before = point_of(&task, point)?;
    let offered = offered(pc, &task, before, body.request)?;
    let kind = [
        PointGesture::Good,
        PointGesture::Complete,
        PointGesture::Redo,
    ]
    .into_iter()
    .find(|kind| (*kind == PointGesture::Good) == body.good && offered.contains(kind))
    .ok_or_else(changed_meanwhile)?;
    let mut added = Vec::new();
    let says = match body.good {
        // "It is good" has no note to show a picture in.
        true if !body.images.is_empty() => return Err(Refusal::bad_request()),
        true => model::good(body.seen),
        false => {
            let given = model::redo_form(before, RedoIn::List).text;
            let mut files = pictures::kept(id, &given, body.keep)?;
            added = pictures::store(pc, &task, body.images, files.len())?;
            files.extend(added.iter().cloned());
            let note = body.note.as_deref().unwrap_or_default();
            model::redo(&pictures::linked(note, &files), body.seen)
        }
    };
    if let Err(error) = pc.judge_point(id, before.id, &says) {
        unless_written(pc, &task, &added, &error);
        return Err(error.into());
    }
    Ok(done(model::done(kind, before)))
}

pub(crate) fn act(
    pc: &Pc<'_>,
    id: &TaskId,
    point: u64,
    body: ActPointBody,
) -> Answer<PointDoneView> {
    use PointGesture as G;
    use PointGestureKind as K;
    let task = task_of(pc, id)?;
    let before = point_of(&task, point)?;
    let kind = match body.gesture {
        K::TakeBack => G::TakeBack,
        K::CancelPromise => G::CancelPromise,
        K::Drop => G::Drop,
        K::Restore => G::Restore,
        K::Recheck => G::Recheck,
        K::Delete => G::Delete,
        // They have words: their own routes.
        K::Good | K::Redo | K::Complete | K::Edit | K::Share => return Err(Refusal::bad_request()),
    };
    if !offered(pc, &task, before, body.request)?.contains(&kind) {
        return Err(changed_meanwhile());
    }
    match kind {
        G::TakeBack => {
            pc.take_back_point(id, before.id)?;
        }
        G::CancelPromise => pc.promise_points(id, &[before.id], None)?,
        G::Drop => {
            pc.drop_point(id, before.id, None)?;
        }
        G::Restore | G::Recheck => {
            pc.restore_point(id, before.id)?;
        }
        _ => pc.delete_point(id, before.id)?,
    }
    Ok(done(model::done(kind, before)))
}

pub(crate) fn edit(pc: &Pc<'_>, id: &TaskId, point: u64, body: EditPointBody) -> Answer<()> {
    let task = task_of(pc, id)?;
    let before = point_of(&task, point)?;
    if !model::gestures(&task, before).offers(PointGesture::Edit) {
        return Err(changed_meanwhile());
    }
    if let Some(change) = changed(id, &before.text, body)? {
        pc.edit_point(id, before.id, &change)?;
    }
    Ok(())
}

/// `None`: nothing changed. The form has the words and the pictures apart.
fn changed(id: &TaskId, before: &str, body: EditPointBody) -> Answer<Option<PointEdit>> {
    let (words, shown) = pictures::split(id, before);
    let kept = pictures::kept(id, before, body.keep)?;
    if body.text.trim() == words.trim() && kept.len() == shown.len() {
        return Ok(None);
    }
    let text = pictures::linked(&body.text, &kept);
    if text.is_empty() {
        let why = honeypot_i18n::tr("api.error.empty_point");
        return Err(Refusal::said(StatusCode::BAD_REQUEST, "empty_point", why));
    }
    Ok(model::edited(before, &text))
}

pub(crate) fn edit_private(
    pc: &Pc<'_>,
    id: &TaskId,
    point: &str,
    body: EditPointBody,
) -> Answer<()> {
    let task = task_of(pc, id)?;
    let before = private_of(pc, id, point)?;
    if let Some(change) = changed(id, &before.text, body)? {
        let text = change.text;
        pc.edit_private_point(id, point, &text, None)?;
        pictures::forget_private(pc, &task, &before.text);
    }
    Ok(())
}

pub(crate) fn share_private(pc: &Pc<'_>, id: &TaskId, point: &str) -> Answer<PointDoneView> {
    let task = task_of(pc, id)?;
    private_of(pc, id, point)?;
    let shared = pc.share_private_point(id, point, model::review(&task))?;
    Ok(done(model::done_private(
        PointGesture::Share,
        Some(&shared),
    )))
}

pub(crate) fn delete_private(pc: &Pc<'_>, id: &TaskId, point: &str) -> Answer<()> {
    let task = task_of(pc, id)?;
    let before = private_of(pc, id, point)?;
    pc.delete_private_point(id, point)?;
    pictures::forget_private(pc, &task, &before.text);
    Ok(())
}

/// Takes a gesture back. The service refuses what can no longer be.
pub(crate) fn undo(pc: &Pc<'_>, id: &TaskId, call: PointUndoCall) -> Answer<()> {
    let task = task_of(pc, id)?;
    match call {
        PointUndoCall::Restore { id: point } => {
            pc.restore_point(id, point_of(&task, point).map_or(point, |p| p.id))?;
        }
        PointUndoCall::Judge {
            id: point,
            good,
            note,
            seen,
        } => {
            pc.judge_point(id, point, &Judgement { good, note, seen })?;
        }
        PointUndoCall::TakeBack { ids } => {
            for point in ids {
                pc.take_back_point(id, point)?;
            }
        }
        PointUndoCall::Promise { back } => {
            for PromiseBackView { ids, to } in back {
                pc.promise_points(id, &ids, to.map(promise))?;
            }
        }
        PointUndoCall::Delete { id: point } => pc.delete_point(id, point)?,
        PointUndoCall::DeletePrivate { id: point } => delete_private(pc, id, &point)?,
    }
    Ok(())
}

fn promise_back((ids, to): (Vec<u64>, Option<PointPromise>)) -> PromiseBackView {
    let to = to.map(|to| match to {
        PointPromise::NextBatch => PointPromiseView::Next,
        PointPromise::Review => PointPromiseView::Review,
    });
    PromiseBackView { ids, to }
}

fn promise(to: PointPromiseView) -> PointPromise {
    match to {
        PointPromiseView::Next => PointPromise::NextBatch,
        PointPromiseView::Review => PointPromise::Review,
    }
}

pub(crate) fn send(pc: &Pc<'_>, id: &TaskId, body: &SendPointsBody) -> Answer<PointDoneView> {
    let before = task_of(pc, id)?;
    if body.ids.is_empty() {
        return Err(Refusal::bad_request());
    }
    let when = match &body.way {
        PointWayView::Agent { execution, agent } => {
            if !is_name(execution) || agent.is_empty() {
                return Err(Refusal::bad_request());
            }
            let to = AgentRef {
                execution: execution.as_str().into(),
                agent: agent.clone(),
            };
            let route = pc.send_points(id, &body.ids, Some(&to))?;
            return Ok(done(model::sent(&body.ids, &route)));
        }
        PointWayView::Next => PointPromise::NextBatch,
        PointWayView::Review => PointPromise::Review,
        // A launch and a new task have their own routes.
        PointWayView::Launch | PointWayView::Task => return Err(Refusal::bad_request()),
    };
    pc.promise_points(id, &body.ids, Some(when))?;
    Ok(done(model::promised(Some(&before), &body.ids, when)))
}

pub(crate) fn to_task(
    pc: &Pc<'_>,
    id: &TaskId,
    body: &PointsToTaskBody,
) -> Answer<PointsMovedView> {
    let task = task_of(pc, id)?;
    let form = model::to_task_form(&task, &body.ids).ok_or_else(changed_meanwhile)?;
    let title = model::task_title(body.title.as_deref().unwrap_or_default());
    let made = pc.points_to_task(id, &form.ids, title.as_deref())?;
    let (text, open) = model::moved_to_task(form.ids.len());
    Ok(PointsMovedView {
        task: made.to_string(),
        text,
        open,
    })
}

fn done(done: Done) -> PointDoneView {
    let undo = done.undo.and_then(|undo| {
        let call = match undo.call {
            Undoing::Restore(id) => PointUndoCall::Restore { id },
            Undoing::Judge(id, says) => PointUndoCall::Judge {
                id,
                good: says.good,
                note: says.note,
                seen: says.seen,
            },
            Undoing::TakeBack(ids) => PointUndoCall::TakeBack { ids },
            Undoing::Promise(back) => PointUndoCall::Promise {
                back: back.into_iter().map(promise_back).collect(),
            },
            Undoing::Delete(id) => PointUndoCall::Delete { id },
            Undoing::DeletePrivate(id) => PointUndoCall::DeletePrivate { id },
            // Held by the page before the call: `PointPageView::delete_held`.
            Undoing::NotSentYet => return None,
        };
        Some(PointUndoView {
            label: undo.label,
            undone: undo.undone,
            call,
        })
    });
    PointDoneView {
        select: None,
        text: done.text,
        undo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_client::task_attachments::TaskAttachmentClient;
    use honeypot_core::answered::DeviceRef;

    #[test]
    fn a_picture_leaves_only_when_nothing_was_written() {
        let client = MockClient::new();
        let free = || Ok(());
        let device = DeviceRef {
            id: "d".into(),
            name: "Phone".into(),
        };
        let pc = Pc::new(&client, &free, device);
        let task = client.board_task(&"t-mails".into()).expect("a task");
        let photo = ImageBody {
            name: "p.png".into(),
            media_type: "image/png".into(),
            data: "iVBORw0KGgpyZXN0".into(),
        };
        let files = pictures::store(&pc, &task, vec![photo], 0).expect("stored");
        let stays = || {
            let all = client.task_attachments(&"p".into(), &task.id);
            let all = all.expect("attachments");
            all.iter()
                .any(|attachment| files.contains(&attachment.file))
        };
        // The answer was lost: the point may be there, and show it.
        for lost in [
            ClientError::Unavailable("cut".into()),
            ClientError::BadResponse("half".into()),
        ] {
            unless_written(&pc, &task, &files, &lost);
            assert!(stays(), "{lost:?}");
        }
        unless_written(&pc, &task, &files, &ClientError::NotFound("task".into()));
        assert!(!stays());
    }
}
