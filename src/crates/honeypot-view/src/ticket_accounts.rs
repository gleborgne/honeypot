//! The guide that adds an account of tickets: what to do on each site, and what was typed.

use honeypot_core::TicketSite;
use honeypot_i18n::{tr, trf};

pub const SITES: [TicketSite; 2] = [TicketSite::Github, TicketSite::AzureDevops];

/// What the guide says of a site. The texts are keys of the catalogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteGuide {
    /// The name of the brand.
    pub name: &'static str,
    /// What its tickets are, and what an account covers.
    pub about: &'static str,
    /// How this computer gets access to them.
    pub connect: &'static str,
    /// The program HoneyPot reads the tickets with, and where to get it.
    pub program: &'static str,
    pub install: &'static str,
    /// What to type in a terminal, in order.
    pub commands: &'static [&'static str],
    pub address: &'static str,
    pub address_hint: &'static str,
    pub address_help: &'static str,
    /// Its program knows several users at a time: one may be named.
    pub login: bool,
}

pub fn guide(site: TicketSite) -> SiteGuide {
    match site {
        TicketSite::Github => SiteGuide {
            name: "GitHub",
            about: "ui.tickets.guide.about.github",
            connect: "ui.tickets.guide.connect.github",
            program: "gh",
            install: "https://cli.github.com",
            commands: &["gh auth login"],
            address: "ui.tickets.guide.address.github",
            address_hint: "ui.tickets.guide.address_hint.github",
            address_help: "ui.tickets.guide.address_help.github",
            login: true,
        },
        TicketSite::AzureDevops => SiteGuide {
            name: "Azure DevOps",
            about: "ui.tickets.guide.about.azure",
            connect: "ui.tickets.guide.connect.azure",
            program: "az",
            install: "https://learn.microsoft.com/cli/azure/install-azure-cli",
            commands: &["az extension add --name azure-devops", "az login"],
            address: "ui.tickets.guide.address.azure",
            address_hint: "ui.tickets.guide.address_hint.azure",
            address_help: "ui.tickets.guide.address_help.azure",
            login: false,
        },
    }
}

/// The site an address is surely of. The service has the last word on the others.
fn site_of(address: &str) -> Option<TicketSite> {
    let address = address.trim().to_lowercase();
    let bare = address
        .split_once("://")
        .map_or(&*address, |(_, rest)| rest);
    let host = bare.split('/').next().unwrap_or_default();
    if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        Some(TicketSite::AzureDevops)
    } else if host == "github.com" || host == "www.github.com" || host.ends_with(".ghe.com") {
        Some(TicketSite::Github)
    } else {
        None
    }
}

/// Why this address cannot be sent for this site, before the service is asked.
pub fn address_problem(site: TicketSite, address: &str) -> Option<String> {
    if address.trim().is_empty() {
        return Some(tr("ui.tickets.guide.no_address"));
    }
    let other = site_of(address).filter(|found| *found != site)?;
    let args = [("site", guide(other).name.to_owned())];
    Some(trf("ui.tickets.guide.other_site", &args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::sample::both;

    #[test]
    fn an_address_of_the_other_site_is_said_at_once() {
        use TicketSite::{AzureDevops, Github};
        for (site, address) in [
            (Github, "github.com/acme/shop"),
            (Github, "https://acme.ghe.com/web"),
            // A server of a company: only the service knows.
            (Github, "github.acme.corp/web"),
            (AzureDevops, " https://dev.azure.com/acme/Shop "),
            (AzureDevops, "https://acme.visualstudio.com/Shop"),
        ] {
            assert_eq!(address_problem(site, address), None, "{address}");
        }
        let [fr, en] = both(|| address_problem(Github, "dev.azure.com/acme").unwrap());
        assert!(fr.contains("Azure DevOps") && en.contains("Azure DevOps"));
        assert_ne!(fr, en);
        assert!(address_problem(AzureDevops, "GitHub.com/acme").is_some());
        assert!(address_problem(Github, "  ").is_some());
    }

    #[test]
    fn the_guide_has_its_words_in_both_languages() {
        for site in SITES {
            let guide = guide(site);
            for key in [
                guide.about,
                guide.connect,
                guide.address,
                guide.address_hint,
                guide.address_help,
            ] {
                let [fr, en] = both(|| tr(key));
                assert!(fr != key && en != key, "{key}");
            }
            assert!(guide.commands.iter().all(|c| c.starts_with(guide.program)));
        }
    }
}
