//! The routes of the tickets, part of the closed list of `routes.rs` and behind the same door.

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::caller::{Body, Caller};
use crate::dto::{
    ImportedTicket, TicketAccountView, TicketImportBody, TicketSearchBody, TicketsFound,
};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::tickets;

/// The text of a task goes there and comes back.
const WITH_TEXT: usize = 1024 * 1024;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/tickets", get(accounts))
        .route("/api/tickets/search", post(search))
        .route("/api/tickets/import", post(import))
        .layer(DefaultBodyLimit::max(WITH_TEXT))
}

async fn accounts(caller: Caller) -> Answer<Json<Vec<TicketAccountView>>> {
    caller.ask(tickets::accounts).await.map(Json)
}

async fn search(caller: Caller, Body(body): Body<TicketSearchBody>) -> Answer<Json<TicketsFound>> {
    caller
        .ask(move |pc| tickets::search(pc, &body))
        .await
        .map(Json)
}

async fn import(
    caller: Caller,
    Body(body): Body<TicketImportBody>,
) -> Answer<Json<ImportedTicket>> {
    caller
        .ask(move |pc| tickets::import(pc, &body))
        .await
        .map(Json)
}
