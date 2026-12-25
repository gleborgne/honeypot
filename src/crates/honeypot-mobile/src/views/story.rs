//! "What happened?": the concierge tells what went on since the last visit.

use honeypot_client::ClientError;
use honeypot_view::board::{Asked, told};

use super::board::{Read, phone_links};
use crate::caller::Pc;
use crate::dto::StoryView;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// 404 when the concierge is off: the question has no place on the screen.
pub(crate) fn tell(pc: &Pc<'_>) -> Answer<StoryView> {
    let read = Read::of(pc)?;
    // Without a mark, the service tells the last day.
    let since = pc.visit().ok().flatten().map(|visit| visit.mark);
    let asked = match pc.what_happened(since) {
        Ok(happened) => Asked::Told(happened, pc.now),
        Err(
            error
            @ (ClientError::Unavailable(_) | ClientError::Unauthorized | ClientError::Loading),
        ) => return Err(error.into()),
        Err(ClientError::Api { code, .. }) if code == crate::pc::NOT_PAIRED => {
            return Err(Refusal::not_paired());
        }
        Err(error) => Asked::Refused(error),
    };
    let told = told(&asked, &read.scene(pc)).ok_or_else(Refusal::not_found)?;
    Ok(StoryView {
        text: phone_links(&without_folders(&told.text)),
        author: told.author,
        again: told.again,
        close: told.close,
    })
}
