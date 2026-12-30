//! The tickets of GitHub and Azure DevOps a task can start from (spec §8): the accounts to read
//! them with, their lists, and one ticket.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use honeypot_core::{Ticket, TicketAccount, TicketAccountDraft, TicketLine, TicketSite};
use honeypot_store::MachineSettings;
use honeypot_workspace::tickets::{TicketLink, TicketPlace, account_for};
use serde::Deserialize;

use super::{ApiJson, ApiQuery, settings};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tickets", get(read))
        .route("/tickets/accounts", get(accounts).post(add))
        .route("/tickets/accounts/{account}", put(change).delete(remove))
        .route("/tickets/accounts/{account}/tickets", get(list))
}

fn known(core: &Core) -> ApiResult<Vec<TicketAccount>> {
    let settings = MachineSettings::load(&core.layout).map_err(ApiError::internal)?;
    Ok(settings.ticket_accounts)
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found("unknown_ticket_account", format!("no ticket account {id}"))
}

/// The account a draft describes, unless `others` has it.
fn account(
    id: String,
    draft: TicketAccountDraft,
    others: &[TicketAccount],
) -> ApiResult<TicketAccount> {
    let place = TicketPlace::of(&draft.address).ok_or_else(|| {
        ApiError::invalid(
            "invalid_ticket_address",
            "not an address of GitHub or Azure DevOps",
        )
    })?;
    let site = place.site();
    let login = draft.login.map(|login| login.trim().to_owned());
    let account = TicketAccount {
        id,
        site,
        address: place.address(),
        // `az` has one user at a time.
        login: login.filter(|login| !login.is_empty() && site == TicketSite::Github),
    };
    let same = |other: &TicketAccount| {
        other.id != account.id
            && other.address.eq_ignore_ascii_case(&account.address)
            && other.login == account.login
    };
    if others.iter().any(same) {
        return Err(ApiError::conflict(
            "ticket_account_exists",
            "this account is already there",
        ));
    }
    Ok(account)
}

async fn accounts(State(state): State<AppState>) -> ApiResult<Json<Vec<TicketAccount>>> {
    Ok(Json(known(&state.core)?))
}

async fn add(
    State(state): State<AppState>,
    ApiJson(draft): ApiJson<TicketAccountDraft>,
) -> ApiResult<(StatusCode, Json<TicketAccount>)> {
    let id = uuid::Uuid::new_v4().to_string();
    let new = settings::change_ticket_accounts(&state.core, |all| {
        let new = account(id, draft, all)?;
        all.push(new.clone());
        Ok(new)
    })?;
    Ok((StatusCode::CREATED, Json(new)))
}

async fn change(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<TicketAccountDraft>,
) -> ApiResult<Json<TicketAccount>> {
    let new = settings::change_ticket_accounts(&state.core, |all| {
        let new = account(id.clone(), draft, all)?;
        let old = all.iter_mut().find(|one| one.id == id);
        *old.ok_or_else(|| unknown(&id))? = new.clone();
        Ok(new)
    })?;
    Ok(Json(new))
}

/// The tasks made from its tickets keep their link.
async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    settings::change_ticket_accounts(&state.core, |all| {
        let before = all.len();
        all.retain(|one| one.id != id);
        if all.len() == before {
            return Err(unknown(&id));
        }
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// `why`: the words of `gh` or `az`, which say what to do ("run gh auth login").
fn site_failed(why: String) -> ApiError {
    ApiError::conflict("ticket_site_failed", why)
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    search: String,
}

async fn list(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ApiQuery(query): ApiQuery<Search>,
) -> ApiResult<Json<Vec<TicketLine>>> {
    let known = known(&state.core)?;
    let account = known.iter().find(|one| one.id == id);
    let account = account.ok_or_else(|| unknown(&id))?;
    let found = state.core.tickets.list(account, &query.search).await;
    found.map(Json).map_err(site_failed)
}

#[derive(Deserialize)]
struct Link {
    url: String,
}

/// Without an account that covers it, the ticket is read as the user the tool is signed in as.
async fn read(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<Link>,
) -> ApiResult<Json<Ticket>> {
    let link = TicketLink::of(&query.url).ok_or_else(|| {
        ApiError::invalid(
            "invalid_ticket_link",
            "not the link of a ticket of GitHub or Azure DevOps",
        )
    })?;
    let known = known(&state.core)?;
    let ticket = state.core.tickets.read(&link, account_for(&known, &link));
    ticket.await.map(Json).map_err(site_failed)
}
