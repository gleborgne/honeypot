//! The tickets of GitHub and Azure DevOps a new task is made from.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/tickets`: where the PC reads tickets.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TicketAccountView {
    pub id: String,
    /// `github.com/acme/shop`.
    pub name: String,
}

/// `POST /api/tickets/search`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TicketSearchBody {
    /// `None`: there is none, only a link can be given.
    pub account: Option<String>,
    /// Words, a number, or the link of a ticket. Empty: the open ones.
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TicketsFound {
    /// The words are the link of a ticket: it is the one to import.
    pub link: Option<String>,
    pub tickets: Vec<TicketRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TicketRow {
    pub url: String,
    /// `#12`.
    pub reference: String,
    pub title: String,
    /// "acme/shop · Active · already has a task".
    pub detail: String,
}

/// `POST /api/tickets/import`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct TicketImportBody {
    pub link: String,
    /// What is written already.
    pub text: String,
    /// `ImportedTicket::own` of the ticket this one replaces.
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ImportedTicket {
    pub url: String,
    pub reference: String,
    /// The text of the task from now on.
    pub text: String,
    /// The part of it that comes from the ticket.
    pub own: String,
}
