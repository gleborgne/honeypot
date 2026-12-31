//! The demo's ticket accounts and their tickets.

use honeypot_core::{ProjectId, Ticket, TicketAccount, TicketAccountDraft, TicketLine, TicketSite};

use super::MockClient;
use crate::tickets::TicketsClient;
use crate::{ClientError, ClientResult};

const GITHUB: &str = "https://github.com/demo/programme";
const AZURE: &str = "https://dev.azure.com/demo/honeypot";

pub(super) struct Tickets {
    accounts: Vec<TicketAccount>,
    next: u32,
}

impl Default for Tickets {
    fn default() -> Self {
        let account = |id: &str, site, address: &str, found| TicketAccount {
            id: id.into(),
            site,
            address: address.into(),
            login: None,
            found,
            projects: found
                .then(|| ProjectId::from("honeypot"))
                .into_iter()
                .collect(),
        };
        Self {
            accounts: vec![
                account("tickets-1", TicketSite::Github, GITHUB, false),
                account("tickets-2", TicketSite::AzureDevops, AZURE, true),
            ],
            next: 3,
        }
    }
}

fn all(site: TicketSite) -> Vec<TicketLine> {
    let line = |url: String, number: u32, title: &str, state: &str| TicketLine {
        url,
        reference: format!("#{number}"),
        title: title.into(),
        place: String::new(),
        state: state.into(),
    };
    match site {
        TicketSite::Github => [
            (128, "Les sessions ne sont pas triées par heure"),
            (121, "Exporter le programme en PDF"),
            (97, "Le filtre par salle s'efface au retour"),
        ]
        .map(|(n, title)| line(format!("{GITHUB}/issues/{n}"), n, title, ""))
        .into(),
        TicketSite::AzureDevops => [
            (
                4812,
                "Import des tickets Azure DevOps",
                "User Story · Active",
            ),
            (
                4790,
                "Le bandeau de connexion s'affiche en double",
                "Bug · New",
            ),
        ]
        .map(|(n, title, state)| line(format!("{AZURE}/_workitems/edit/{n}"), n, title, state))
        .into(),
    }
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: String::new(),
    }
}

impl TicketsClient for MockClient {
    fn ticket_accounts(&self) -> ClientResult<Option<Vec<TicketAccount>>> {
        Ok(Some(self.lock().tickets.accounts.clone()))
    }

    fn save_ticket_account(
        &self,
        id: Option<&str>,
        draft: &TicketAccountDraft,
    ) -> ClientResult<TicketAccount> {
        let typed = draft.address.trim().trim_start_matches("https://");
        let site = match typed.split('/').next() {
            Some("github.com") => TicketSite::Github,
            Some("dev.azure.com") => TicketSite::AzureDevops,
            _ => return Err(refused("invalid_ticket_address")),
        };
        let mut state = self.lock();
        let tickets = &mut state.tickets;
        let address = format!("https://{typed}");
        let same = |a: &TicketAccount| a.address == address && Some(a.id.as_str()) != id;
        if tickets.accounts.iter().any(same) {
            return Err(refused("ticket_account_exists"));
        }
        let mut account = TicketAccount {
            id: id.unwrap_or_default().to_owned(),
            site,
            address,
            login: draft.login.clone().filter(|l| !l.trim().is_empty()),
            found: false,
            projects: Vec::new(),
        };
        match id {
            Some(id) => {
                let old = tickets.accounts.iter_mut().find(|a| a.id == id);
                *old.ok_or_else(|| refused("unknown_ticket_account"))? = account.clone();
            }
            None => {
                account.id = format!("tickets-{}", tickets.next);
                tickets.next += 1;
                tickets.accounts.push(account.clone());
            }
        }
        Ok(account)
    }

    fn remove_ticket_account(&self, id: &str) -> ClientResult<()> {
        self.lock().tickets.accounts.retain(|a| a.id != id);
        Ok(())
    }

    fn tickets(&self, account: &str, words: &str) -> ClientResult<Vec<TicketLine>> {
        let state = self.lock();
        let account = state.tickets.accounts.iter().find(|a| a.id == account);
        let account = account.ok_or_else(|| refused("unknown_ticket_account"))?;
        let words = words.to_lowercase();
        let holds = |line: &TicketLine| {
            let text = format!("{} {}", line.reference, line.title).to_lowercase();
            words.split_whitespace().all(|word| text.contains(word))
        };
        Ok(all(account.site).into_iter().filter(holds).collect())
    }

    fn ticket(&self, link: &str) -> ClientResult<Ticket> {
        let mut known = [TicketSite::Github, TicketSite::AzureDevops]
            .into_iter()
            .flat_map(all);
        let line = known
            .find(|line| line.url == link.trim())
            .ok_or_else(|| refused("invalid_ticket_link"))?;
        Ok(Ticket {
            url: line.url,
            reference: line.reference,
            title: line.title,
            // Demo data (not UI text).
            body: "Vu ce matin sur le site de démonstration.\n\n- [ ] corriger\n- [ ] ajouter un \
                   test"
                .into(),
        })
    }
}
