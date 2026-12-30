//! A task an agent proposes: made as it was written, or left aside.

use honeypot_client::DecisionBody;
use honeypot_core::RequestId;

use super::request::unknown_or_answered;
use crate::caller::Pc;
use crate::dto::Created;
use crate::refusal::Answer;

/// Only one that still waits.
fn open(pc: &Pc<'_>, id: &RequestId) -> Answer<()> {
    let inbox = pc.inbox()?;
    let mut proposals =
        (inbox.iter()).filter(|asked| matches!(asked.body, DecisionBody::TaskProposal { .. }));
    match proposals.any(|asked| asked.id == *id) {
        true => Ok(()),
        false => Err(unknown_or_answered(pc, id)),
    }
}

pub(crate) fn accept(pc: &Pc<'_>, id: &RequestId) -> Answer<Created> {
    open(pc, id)?;
    Ok(Created {
        id: pc.accept_proposal(id)?.to_string(),
        warning: None,
    })
}

pub(crate) fn dismiss(pc: &Pc<'_>, id: &RequestId) -> Answer<()> {
    open(pc, id)?;
    let answer = honeypot_client::Answer::DismissProposal.into();
    pc.answer_from(&pc.device, id, answer, Vec::new())?;
    Ok(())
}
