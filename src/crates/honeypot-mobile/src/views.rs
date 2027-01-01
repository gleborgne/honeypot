//! What each screen of the phone shows, worded with `honeypot_view` like the screens of the PC,
//! and the writes that go with it. Everything here runs on a thread that may block and speaks the
//! language of the phone.

pub(crate) mod accounts;
pub(crate) mod agent_review;
pub(crate) mod agents;
pub(crate) mod board;
pub(crate) mod chat;
pub(crate) mod conversation;
pub(crate) mod credit;
pub(crate) mod deletion;
pub(crate) mod delivery;
pub(crate) mod document;
pub(crate) mod effects;
mod glance;
mod links;
mod logbook;
pub(crate) mod logbook_edit;
mod menu;
pub(crate) mod new_agent;
pub(crate) mod new_task;
pub(crate) mod permission;
pub(crate) mod planning;
mod point_pictures;
pub(crate) mod points;
pub(crate) mod points_writes;
pub(crate) mod project_writes;
pub(crate) mod projects;
pub(crate) mod proposal;
pub(crate) mod request;
pub(crate) mod request_edit;
pub(crate) mod review;
pub(crate) mod review_writes;
mod same_question;
pub(crate) mod shelf;
mod steps;
pub(crate) mod story;
pub(crate) mod task;
pub(crate) mod team;
pub(crate) mod thread;
pub(crate) mod tickets;
pub(crate) mod tries;
mod turns;
pub(crate) mod visit;
mod waiting_code;

#[cfg(test)]
mod tests;

use axum::http::StatusCode;
use honeypot_i18n::trf;

use crate::dto::{AnswerBody, Choice};
use crate::refusal::{Answer, Refusal};

/// "tests: 2 of them fail".
pub(crate) fn labelled(label: &str, text: &str) -> String {
    trf(
        "mobile_gateway.labelled",
        &[("label", label.to_owned()), ("text", text.to_owned())],
    )
}

/// Checks an answer against the choices the server itself offers now: a kind it does not offer,
/// one only the PC may give, words that miss, or a risk the human did not say yes to, and nothing is done. Gives the words.
pub(crate) fn accept(choices: &[Choice], body: &AnswerBody) -> Answer<String> {
    let refused = |code| Refusal::new(StatusCode::BAD_REQUEST, code);
    let choice = (choices.iter().find(|choice| choice.kind == body.kind))
        .ok_or_else(|| refused("not_a_choice"))?;
    if choice.blocked.is_some() {
        return Err(Refusal::conflict("only_on_pc"));
    }
    let words = body.text.as_deref().unwrap_or_default().trim().to_owned();
    let has_picture = body.kind == crate::dto::AnswerKind::RequestChanges
        && body
            .images
            .as_ref()
            .is_some_and(|images| !images.is_empty());
    if choice.needs_text && words.is_empty() && !has_picture {
        return Err(refused("words_needed"));
    }
    if choice.confirm.is_some() && !body.confirmed {
        return Err(Refusal::conflict("confirmation_required"));
    }
    Ok(words)
}
