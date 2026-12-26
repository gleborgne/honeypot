//! What the human has seen: they are here, "All seen" and its undo, a task opened, an alert
//! hidden. The service keeps one mark for the PC and the phones.

use honeypot_client::DecisionBody;
use honeypot_core::{RequestId, TaskId};
use jiff::Timestamp;

use crate::caller::Pc;
use crate::dto::{SeenView, UndoSeenBody};
use crate::refusal::{Answer, Refusal};

pub(crate) fn present(pc: &Pc<'_>) -> Answer<()> {
    Ok(pc.present()?)
}

pub(crate) fn seen(pc: &Pc<'_>) -> Answer<SeenView> {
    let old_mark = pc.seen()?.map(|mark| mark.to_string());
    Ok(SeenView { old_mark })
}

pub(crate) fn undo(pc: &Pc<'_>, body: &UndoSeenBody) -> Answer<()> {
    let mark: Timestamp = body.mark.parse().map_err(|_| Refusal::bad_request())?;
    Ok(pc.put_visit(mark)?)
}

pub(crate) fn opened(pc: &Pc<'_>, id: &TaskId) -> Answer<()> {
    Ok(pc.task_opened(id)?)
}

/// Only an alert is hidden this way, never a request. One that is gone already is hidden.
pub(crate) fn hide_alert(pc: &Pc<'_>, id: &RequestId) -> Answer<()> {
    let inbox = pc.inbox()?;
    match inbox.iter().find(|decision| &decision.id == id) {
        Some(found) if matches!(found.body, DecisionBody::StuckAlert { .. }) => {
            Ok(pc.dismiss_alert(id)?)
        }
        Some(_) => Err(Refusal::not_found()),
        None => Ok(()),
    }
}
