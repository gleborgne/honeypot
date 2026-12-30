//! The tickets of GitHub and Azure DevOps a task can start from (`/tickets`), and the accounts
//! they are read with. Like the other settings, the cache does not keep them.

use std::time::Duration;

use honeypot_core::{Ticket, TicketAccount, TicketAccountDraft, TicketLine};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::cache::CachedClient;
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult};

/// The service gives its tools two minutes, and may call them twice.
const SITE_LIMIT: Duration = Duration::from_secs(4 * 60 + 10);

pub trait TicketsClient {
    /// `None` when the service is older than the tickets.
    fn ticket_accounts(&self) -> ClientResult<Option<Vec<TicketAccount>>> {
        Ok(None)
    }
    /// `id`: the account to change; a new one without it.
    fn save_ticket_account(
        &self,
        id: Option<&str>,
        draft: &TicketAccountDraft,
    ) -> ClientResult<TicketAccount> {
        let _ = (id, draft);
        Err(ClientError::NotFound("tickets".into()))
    }
    fn remove_ticket_account(&self, id: &str) -> ClientResult<()> {
        Err(ClientError::NotFound(id.into()))
    }
    /// The open tickets of an account that hold these words. Asks the site: it takes seconds.
    fn tickets(&self, account: &str, words: &str) -> ClientResult<Vec<TicketLine>> {
        let _ = words;
        Err(ClientError::NotFound(account.into()))
    }
    /// One ticket by its link, of a known account or not. Asks the site too.
    fn ticket(&self, link: &str) -> ClientResult<Ticket> {
        Err(ClientError::NotFound(link.into()))
    }
}

fn read<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl TicketsClient for HttpClient {
    fn ticket_accounts(&self) -> ClientResult<Option<Vec<TicketAccount>>> {
        self.get_if_known("/tickets/accounts")
    }

    fn save_ticket_account(
        &self,
        id: Option<&str>,
        draft: &TicketAccountDraft,
    ) -> ClientResult<TicketAccount> {
        let body = json!(draft);
        read(&match id {
            Some(id) => {
                let path = format!("/tickets/accounts/{}", segment(id));
                self.send(Method::PUT, &path, Some(&body))?
            }
            None => self.send(Method::POST, "/tickets/accounts", Some(&body))?,
        })
    }

    fn remove_ticket_account(&self, id: &str) -> ClientResult<()> {
        let path = format!("/tickets/accounts/{}", segment(id));
        self.send(Method::DELETE, &path, None).map(|_| ())
    }

    fn tickets(&self, account: &str, words: &str) -> ClientResult<Vec<TicketLine>> {
        let (account, words) = (segment(account), segment(words));
        let path = format!("/tickets/accounts/{account}/tickets?search={words}");
        read(&self.send_within(Method::GET, &path, None, SITE_LIMIT)?)
    }

    fn ticket(&self, link: &str) -> ClientResult<Ticket> {
        let path = format!("/tickets?url={}", segment(link.trim()));
        read(&self.send_within(Method::GET, &path, None, SITE_LIMIT)?)
    }
}

impl TicketsClient for CachedClient {
    fn ticket_accounts(&self) -> ClientResult<Option<Vec<TicketAccount>>> {
        self.inner().ticket_accounts()
    }

    fn save_ticket_account(
        &self,
        id: Option<&str>,
        draft: &TicketAccountDraft,
    ) -> ClientResult<TicketAccount> {
        self.inner().save_ticket_account(id, draft)
    }

    fn remove_ticket_account(&self, id: &str) -> ClientResult<()> {
        self.inner().remove_ticket_account(id)
    }

    fn tickets(&self, account: &str, words: &str) -> ClientResult<Vec<TicketLine>> {
        self.inner().tickets(account, words)
    }

    fn ticket(&self, link: &str) -> ClientResult<Ticket> {
        self.inner().ticket(link)
    }
}
