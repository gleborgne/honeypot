//! The tickets a new task is made from. The PC asks GitHub or Azure DevOps with its own sign-in.

use axum::http::StatusCode;
use honeypot_core::TicketLine;
use honeypot_i18n::tr;
use honeypot_view::tickets as model;

use crate::caller::Pc;
use crate::dto::{
    ImportedTicket, TicketAccountView, TicketImportBody, TicketRow, TicketSearchBody, TicketsFound,
};
use crate::refusal::{Answer, Refusal};

/// A link the page can show: nothing else than a page of a site.
pub(super) fn may_be_kept(link: &str) -> bool {
    model::is_link(link) && link.trim().starts_with("https://")
}

pub(crate) fn accounts(pc: &Pc<'_>) -> Answer<Vec<TicketAccountView>> {
    let known = pc.ticket_accounts()?.ok_or_else(|| {
        let why = tr("ui.tickets.accounts.unknown");
        Refusal::said(StatusCode::CONFLICT, "old_service", why)
    })?;
    let view = |account: &honeypot_core::TicketAccount| TicketAccountView {
        id: account.id.clone(),
        name: account.name().to_owned(),
    };
    Ok(known.iter().map(view).collect())
}

pub(crate) fn search(pc: &Pc<'_>, body: &TicketSearchBody) -> Answer<TicketsFound> {
    let words = body.words.trim();
    let link = model::is_link(words).then(|| words.to_owned());
    let tickets = match &body.account {
        Some(account) if link.is_none() => {
            let found = pc.tickets(account, words)?;
            let board = pc.board()?;
            let row = |line: TicketLine| {
                let taken = model::has_task(&board, &line.url);
                let taken = taken.then(|| tr("ui.tickets.pick.taken"));
                let parts = [line.place, line.state].into_iter().chain(taken);
                let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
                TicketRow {
                    url: line.url,
                    reference: line.reference,
                    title: line.title,
                    detail: parts.join(" · "),
                }
            };
            found.into_iter().map(row).collect()
        }
        _ => Vec::new(),
    };
    Ok(TicketsFound { link, tickets })
}

pub(crate) fn import(pc: &Pc<'_>, body: &TicketImportBody) -> Answer<ImportedTicket> {
    let ticket = pc.ticket(&body.link)?;
    Ok(ImportedTicket {
        text: model::with_ticket(&body.text, body.before.as_deref(), &ticket),
        own: model::text_of(&ticket),
        url: ticket.url,
        reference: ticket.reference,
    })
}
