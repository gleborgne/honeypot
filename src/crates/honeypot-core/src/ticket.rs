//! Tickets of the sites people work with (spec §8, "from a GitHub or Azure DevOps ticket"): the
//! accounts HoneyPot reads them with, and what it reads.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketSite {
    Github,
    AzureDevops,
}

/// A place whose tickets the user picks from. It holds no secret: the command line tool of the
/// site (`gh`, `az`) is signed in by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketAccount {
    pub id: String,
    pub site: TicketSite,
    /// `https://github.com/acme/shop`, `https://github.com/acme`,
    /// `https://dev.azure.com/acme/Shop` or `https://dev.azure.com/acme`.
    pub address: String,
    /// The GitHub user to read with, when `gh` knows several. `None`: the active one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
}

impl TicketAccount {
    /// `github.com/acme/shop`.
    pub fn name(&self) -> &str {
        self.address
            .strip_prefix("https://")
            .unwrap_or(&self.address)
    }
}

/// What the user types for an account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketAccountDraft {
    pub address: String,
    #[serde(default)]
    pub login: Option<String>,
}

/// A ticket in a list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketLine {
    pub url: String,
    /// `#12`.
    pub reference: String,
    pub title: String,
    /// The repository or the project, when the account covers several.
    #[serde(default)]
    pub place: String,
    /// In the words of the site: `Active`, `Bug`…
    #[serde(default)]
    pub state: String,
}

/// A ticket to make a task from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub url: String,
    pub reference: String,
    pub title: String,
    /// Markdown.
    #[serde(default)]
    pub body: String,
}
