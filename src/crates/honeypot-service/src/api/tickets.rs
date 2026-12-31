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

use super::config::blocking;
use super::{ApiJson, ApiQuery, code, settings};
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

/// Starts the id of an account found in a project; its name follows.
const FOUND: &str = "project:";

fn saved(core: &Core) -> ApiResult<MachineSettings> {
    MachineSettings::load(&core.layout).map_err(ApiError::internal)
}

/// The saved accounts, then those of the online repositories of the projects that no saved one
/// covers. Nothing is written: an account found goes away with its project. Waits for git.
fn known(core: &Core) -> ApiResult<Vec<TicketAccount>> {
    let settings = saved(core)?;
    let mut all = settings.ticket_accounts;
    for of in code::added_origins(core)? {
        for origin in of.repos.into_iter().filter_map(|repo| repo.origin) {
            let Some(place) = TicketPlace::of(&origin) else {
                continue;
            };
            let mut covered = false;
            for account in &mut all {
                let its = TicketPlace::of(&account.address);
                if its.is_some_and(|its| its.covers(&place).is_some()) {
                    covered = true;
                    if !account.projects.contains(&of.project) {
                        account.projects.push(of.project.clone());
                    }
                }
            }
            let address = place.address();
            if covered || is_hidden(&settings.hidden_ticket_accounts, &address) {
                continue;
            }
            let mut account = TicketAccount {
                id: String::new(),
                site: place.site(),
                address,
                login: None,
                found: true,
                projects: vec![of.project.clone()],
            };
            account.id = format!("{FOUND}{}", account.name());
            all.push(account);
        }
    }
    Ok(all)
}

fn is_hidden(hidden: &[String], address: &str) -> bool {
    hidden.iter().any(|one| one.eq_ignore_ascii_case(address))
}

fn hide(settings: &mut MachineSettings, address: String) {
    if !is_hidden(&settings.hidden_ticket_accounts, &address) {
        settings.hidden_ticket_accounts.push(address);
    }
}

fn show(settings: &mut MachineSettings, address: &str) {
    let hidden = &mut settings.hidden_ticket_accounts;
    hidden.retain(|one| !one.eq_ignore_ascii_case(address));
}

/// The account with this id, saved or found.
async fn one(state: &AppState, id: &str) -> ApiResult<TicketAccount> {
    let all = match id.starts_with(FOUND) {
        true => blocking(state, known).await?,
        false => saved(&state.core)?.ticket_accounts,
    };
    let one = all.into_iter().find(|one| one.id == id);
    one.ok_or_else(|| unknown(id))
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
        found: false,
        projects: Vec::new(),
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
    blocking(&state, |core| known(core).map(Json)).await
}

async fn add(
    State(state): State<AppState>,
    ApiJson(draft): ApiJson<TicketAccountDraft>,
) -> ApiResult<(StatusCode, Json<TicketAccount>)> {
    let id = uuid::Uuid::new_v4().to_string();
    let new = settings::change_ticket_accounts(&state.core, |settings| {
        let new = account(id, draft, &settings.ticket_accounts)?;
        show(settings, &new.address);
        settings.ticket_accounts.push(new.clone());
        Ok(new)
    })?;
    Ok((StatusCode::CREATED, Json(new)))
}

/// An account found in a project becomes a saved one, with an id of its own.
async fn change(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<TicketAccountDraft>,
) -> ApiResult<Json<TicketAccount>> {
    let old = one(&state, &id).await?;
    let new = settings::change_ticket_accounts(&state.core, |settings| {
        let kept = match old.found {
            true => uuid::Uuid::new_v4().to_string(),
            false => id.clone(),
        };
        let new = account(kept, draft, &settings.ticket_accounts)?;
        if old.found {
            hide(settings, old.address);
            settings.ticket_accounts.push(new.clone());
        } else {
            let mut all = settings.ticket_accounts.iter_mut();
            let old = all.find(|one| one.id == id);
            *old.ok_or_else(|| unknown(&id))? = new.clone();
        }
        show(settings, &new.address);
        Ok(new)
    })?;
    Ok(Json(new))
}

/// The tasks made from its tickets keep their link. The projects do not bring it back.
async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let old = one(&state, &id).await?;
    settings::change_ticket_accounts(&state.core, |settings| {
        settings.ticket_accounts.retain(|one| one.id != id);
        hide(settings, old.address);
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
    let account = one(&state, &id).await?;
    let found = state.core.tickets.list(&account, &query.search).await;
    found.map(Json).map_err(site_failed)
}

#[derive(Deserialize)]
struct Link {
    url: String,
}

/// Without a saved account that covers it, the ticket is read as the user the tool is signed in
/// as: an account found in a project names no other.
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
    let accounts = saved(&state.core)?.ticket_accounts;
    let ticket = state
        .core
        .tickets
        .read(&link, account_for(&accounts, &link));
    ticket.await.map(Json).map_err(site_failed)
}
