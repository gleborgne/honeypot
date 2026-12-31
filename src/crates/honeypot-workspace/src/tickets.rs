//! Reads the tickets of GitHub and Azure DevOps, with the tool the user is signed in to (`gh`,
//! `az`). Nothing is written there, and HoneyPot stores no token.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use honeypot_core::{Ticket, TicketAccount, TicketLine, TicketSite};
use serde_json::Value;

use crate::actions::Lack;
use crate::git_host::{CliGitHost, array, json, owned, text_file};
use crate::html_text::markdown;
use crate::remote::{decoded, encoded, github_host, split};

/// Tickets of a list.
const MAX_LINES: usize = 50;

/// Where tickets are: what the address of an account names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketPlace {
    GitHub {
        host: String,
        owner: String,
        /// `None`: every repository of the owner.
        repo: Option<String>,
    },
    AzureDevOps {
        /// `https://dev.azure.com/<organization>`.
        organization: String,
        /// `None`: every project of the organization.
        project: Option<String>,
    },
}

/// The link of one ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketLink {
    pub place: TicketPlace,
    pub number: u64,
}

/// The parts of a pasted address: host, path, query.
fn parts(address: &str) -> Option<(String, Vec<String>, String)> {
    let address = address.trim();
    let address = address.split('#').next().unwrap_or_default();
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let whole = match path.split_once("://") {
        Some((scheme, _)) if !["http", "https"].contains(&scheme) => return None,
        Some(_) => format!("{path}/"),
        None => format!("https://{path}/"),
    };
    let (host, path) = split(&whole)?;
    let parts = path.split('/').filter(|p| !p.is_empty()).map(decoded);
    Some((host, parts.collect(), query.to_owned()))
}

/// The names GitHub accepts.
fn is_github_name(name: &str) -> bool {
    let known = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    !name.is_empty() && name.chars().all(known)
}

/// The organization of an Azure DevOps address, and the parts after it.
fn azure<'a>(host: &str, parts: &'a [String]) -> Option<(String, &'a [String])> {
    let (name, rest) = if host == "dev.azure.com" {
        let (name, rest) = parts.split_first()?;
        (name.as_str(), rest)
    } else {
        let name = host.strip_suffix(".visualstudio.com")?;
        let rest = match parts {
            [first, rest @ ..] if first.eq_ignore_ascii_case("DefaultCollection") => rest,
            all => all,
        };
        (name, rest)
    };
    Some((format!("https://dev.azure.com/{}", encoded(name)), rest))
}

/// The project comes first, unless the address is one of the whole organization.
fn project_of(parts: &[String]) -> Option<String> {
    parts.first().filter(|p| !p.starts_with('_')).cloned()
}

impl TicketPlace {
    /// `None`: not an address of GitHub or Azure DevOps.
    pub fn of(address: &str) -> Option<Self> {
        let (host, parts, _) = parts(address)?;
        if let Some(host) = github_host(&host) {
            let owner = parts.first()?.clone();
            let repo = parts
                .get(1)
                .map(|repo| repo.strip_suffix(".git").unwrap_or(repo).to_owned());
            let known = is_github_name(&owner) && repo.as_deref().is_none_or(is_github_name);
            return known.then_some(Self::GitHub { host, owner, repo });
        }
        let (organization, rest) = azure(&host, &parts)?;
        Some(Self::AzureDevOps {
            organization,
            project: project_of(rest),
        })
    }

    pub fn site(&self) -> TicketSite {
        match self {
            Self::GitHub { .. } => TicketSite::Github,
            Self::AzureDevOps { .. } => TicketSite::AzureDevops,
        }
    }

    /// The address an account keeps, the same however it was typed.
    pub fn address(&self) -> String {
        let (start, last) = match self {
            Self::GitHub { host, owner, repo } => (format!("https://{host}/{owner}"), repo),
            Self::AzureDevOps {
                organization,
                project,
            } => (organization.clone(), project),
        };
        match last {
            Some(last) => format!("{start}/{last}"),
            None => start,
        }
    }

    /// How well this place covers `other`: 2 for the same one, 1 for its owner or its
    /// organization. The sites do not look at capitals.
    pub fn covers(&self, other: &Self) -> Option<u8> {
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let last = |mine: &Option<String>, its: &Option<String>| match (mine, its) {
            (None, _) => Some(1),
            (Some(mine), Some(its)) if same(mine, its) => Some(2),
            _ => None,
        };
        match (self, other) {
            (
                Self::GitHub { host, owner, repo },
                Self::GitHub {
                    host: h,
                    owner: o,
                    repo: r,
                },
            ) if same(host, h) && same(owner, o) => last(repo, r),
            (
                Self::AzureDevOps {
                    organization,
                    project,
                },
                Self::AzureDevOps {
                    organization: o,
                    project: p,
                },
            ) if same(organization, o) => last(project, p),
            _ => None,
        }
    }
}

impl TicketLink {
    /// `None`: not the link of a ticket.
    pub fn of(link: &str) -> Option<Self> {
        let (host, parts, query) = parts(link)?;
        let words: Vec<&str> = parts.iter().map(String::as_str).collect();
        if github_host(&host).is_some() {
            let [_, _, "issues", number, ..] = words[..] else {
                return None;
            };
            return Some(Self {
                place: TicketPlace::of(link)?,
                number: number.parse().ok()?,
            });
        }
        let (organization, rest) = azure(&host, &parts)?;
        // The page of the ticket, or a board that shows it.
        let page = rest
            .iter()
            .position(|part| part == "_workitems")
            .and_then(|at| rest.get(at + 1..))
            .and_then(|after| match after {
                [edit, number, ..] if edit == "edit" => number.parse().ok(),
                _ => None,
            });
        let shown = || {
            let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
            let (_, number) = pairs.find(|(key, _)| key.eq_ignore_ascii_case("workitem"))?;
            number.parse().ok()
        };
        Some(Self {
            number: page.or_else(shown)?,
            place: TicketPlace::AzureDevOps {
                organization,
                project: project_of(rest),
            },
        })
    }
}

/// The account to read a ticket with: the one that names its place best.
pub fn account_for<'a>(
    accounts: &'a [TicketAccount],
    link: &TicketLink,
) -> Option<&'a TicketAccount> {
    let near = |account: &TicketAccount| TicketPlace::of(&account.address)?.covers(&link.place);
    accounts
        .iter()
        .filter_map(|account| Some((near(account)?, account)))
        .max_by_key(|(near, _)| *near)
        .map(|(_, account)| account)
}

/// Reads tickets. The real one is [`CliGitHost`].
#[async_trait]
pub trait TicketReader: Send + Sync {
    /// The open tickets of an account that hold these words, the last changed first. A number
    /// finds its ticket.
    async fn list(&self, account: &TicketAccount, words: &str) -> Result<Vec<TicketLine>, String>;

    /// `account`: the one that covers it, if any.
    async fn read(
        &self,
        link: &TicketLink,
        account: Option<&TicketAccount>,
    ) -> Result<Ticket, String>;
}

#[async_trait]
impl TicketReader for CliGitHost {
    async fn list(&self, account: &TicketAccount, words: &str) -> Result<Vec<TicketLine>, String> {
        let words = words.trim();
        let number = words.trim_start_matches('#').parse::<u64>().ok();
        match TicketPlace::of(&account.address) {
            Some(TicketPlace::GitHub { host, owner, repo }) => {
                let gh = Gh::new(self, &host, account.login.as_deref()).await?;
                if let (Some(repo), Some(number)) = (&repo, number)
                    && let Ok(ticket) = gh.read(&owner, repo, number).await
                {
                    return Ok(vec![TicketLine {
                        url: ticket.url,
                        reference: ticket.reference,
                        title: ticket.title,
                        ..TicketLine::default()
                    }]);
                }
                gh.list(&owner, repo.as_deref(), words).await
            }
            Some(TicketPlace::AzureDevOps {
                organization,
                project,
            }) => {
                self.azure_list(&organization, project.as_deref(), words, number)
                    .await
            }
            None => Err(Lack::UnsupportedHost {
                host: account.name().to_owned(),
            }
            .text()),
        }
    }

    async fn read(
        &self,
        link: &TicketLink,
        account: Option<&TicketAccount>,
    ) -> Result<Ticket, String> {
        match &link.place {
            TicketPlace::GitHub { host, owner, repo } => {
                let login = account.and_then(|account| account.login.as_deref());
                let gh = Gh::new(self, host, login).await?;
                gh.read(owner, repo.as_deref().unwrap_or_default(), link.number)
                    .await
            }
            TicketPlace::AzureDevOps { organization, .. } => {
                self.azure_read(organization, link.number).await
            }
        }
    }
}

// ---------------------------------------------------------------- GitHub

/// `gh` on one host, as one user.
struct Gh<'a> {
    tool: &'a CliGitHost,
    program: PathBuf,
    host: &'a str,
    env: Vec<(&'static str, String)>,
}

impl<'a> Gh<'a> {
    async fn new(tool: &'a CliGitHost, host: &'a str, login: Option<&str>) -> Result<Self, String> {
        let missing = Lack::MissingProgram { program: "gh" };
        let program = tool.gh().ok_or_else(|| missing.text())?;
        let mut env = vec![("GH_HOST", host.to_owned())];
        if let Some(login) = login {
            // `gh` has no option to act as another of its users: it lends the token of that one,
            // which goes to the next call only.
            let mut args = owned(&["auth", "token"]);
            args.push(format!("--hostname={host}"));
            args.push(format!("--user={login}"));
            let token = tool.run(&program, args, &anywhere()).await?;
            let key = if host == "github.com" || host.ends_with(".ghe.com") {
                "GH_TOKEN"
            } else {
                "GH_ENTERPRISE_TOKEN"
            };
            env.push((key, token.trim().to_owned()));
        }
        Ok(Self {
            tool,
            program,
            host,
            env,
        })
    }

    async fn run(&self, args: Vec<String>) -> Result<Value, String> {
        let dir = anywhere();
        let run = self.tool.run_with(&self.program, args, &dir, &self.env);
        json(&run.await?)
    }

    async fn list(
        &self,
        owner: &str,
        repo: Option<&str>,
        words: &str,
    ) -> Result<Vec<TicketLine>, String> {
        let mut args = owned(&["search", "issues", "--state=open", "--sort=updated"]);
        args.push("--json=number,title,url,repository".to_owned());
        args.push(format!("--limit={MAX_LINES}"));
        args.push(match repo {
            Some(repo) => format!("--repo={owner}/{repo}"),
            None => format!("--owner={owner}"),
        });
        if !words.is_empty() {
            // One argument a word: `gh` looks for several words in one argument as a phrase.
            args.push("--".to_owned());
            args.extend(words.split_whitespace().map(str::to_owned));
        }
        let found = self.run(args).await?;
        let line = |issue: &Value| {
            let place = match repo {
                Some(_) => String::new(),
                None => text(&issue["repository"]["name"]),
            };
            Some(TicketLine {
                url: issue["url"].as_str()?.to_owned(),
                reference: format!("#{}", issue["number"].as_u64()?),
                title: text(&issue["title"]),
                place,
                state: String::new(),
            })
        };
        Ok(array(&found).iter().filter_map(line).collect())
    }

    async fn read(&self, owner: &str, repo: &str, number: u64) -> Result<Ticket, String> {
        let mut args = owned(&["issue", "view", "--json=number,title,url,body"]);
        args.push(format!("--repo={}/{owner}/{repo}", self.host));
        args.push(number.to_string());
        let issue = self.run(args).await?;
        Ok(Ticket {
            url: text(&issue["url"]),
            reference: format!("#{number}"),
            title: text(&issue["title"]),
            body: text(&issue["body"]).replace("\r\n", "\n"),
        })
    }
}

// ---------------------------------------------------------------- Azure DevOps

const TITLE: &str = "System.Title";
const STATE: &str = "System.State";
const KIND: &str = "System.WorkItemType";
const PROJECT: &str = "System.TeamProject";
/// What a ticket says, in the order of its page. A bug has steps instead of a description.
const TEXTS: [&str; 4] = [
    "System.Description",
    "Microsoft.VSTS.TCM.ReproSteps",
    "Microsoft.VSTS.TCM.SystemInfo",
    "Microsoft.VSTS.Common.AcceptanceCriteria",
];

/// The question asked to Azure DevOps. The states are those of its own processes.
fn wiql(project: Option<&str>, words: &str, number: Option<u64>) -> String {
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let mut rules = Vec::new();
    if let Some(project) = project {
        rules.push(format!("[{PROJECT}] = {}", quoted(project)));
    }
    match number {
        Some(number) => rules.push(format!("[System.Id] = {number}")),
        None => {
            rules.push(format!(
                "[{STATE}] NOT IN ('Closed', 'Done', 'Completed', 'Resolved', 'Removed', 'Inactive')"
            ));
            let word = |word: &str| format!("[{TITLE}] CONTAINS {}", quoted(word));
            rules.extend(words.split_whitespace().map(word));
        }
    }
    format!(
        "SELECT [System.Id], [{TITLE}], [{STATE}], [{KIND}], [{PROJECT}] FROM WorkItems WHERE {} \
         ORDER BY [System.ChangedDate] DESC",
        rules.join(" AND ")
    )
}

/// The page of a ticket.
fn azure_url(organization: &str, project: &str, number: u64) -> String {
    let project = encoded(project);
    format!("{organization}/{project}/_workitems/edit/{number}")
}

impl CliGitHost {
    async fn azure_run(&self, organization: &str, mut args: Vec<String>) -> Result<Value, String> {
        let missing = Lack::MissingProgram { program: "az" };
        let az = self.az().ok_or_else(|| missing.text())?;
        args.push(format!("--organization={organization}"));
        args.extend(owned(&[
            "--detect=false",
            "--output=json",
            "--only-show-errors",
        ]));
        json(&self.run(&az, args, &anywhere()).await?)
    }

    async fn azure_list(
        &self,
        organization: &str,
        project: Option<&str>,
        words: &str,
        number: Option<u64>,
    ) -> Result<Vec<TicketLine>, String> {
        // Through a file: `az` is a script on Windows, which reads some signs of its arguments.
        let question = text_file(&wiql(project, words, number))?;
        let mut args = owned(&["boards", "query"]);
        args.push(format!("--wiql=@{}", question.path().display()));
        let found = self.azure_run(organization, args).await?;
        let line = |item: &Value| {
            let number = item["id"].as_u64()?;
            let fields = &item["fields"];
            let place = text(&fields[PROJECT]);
            let state = [text(&fields[KIND]), text(&fields[STATE])];
            let state: Vec<_> = state.into_iter().filter(|s| !s.is_empty()).collect();
            Some(TicketLine {
                url: azure_url(organization, &place, number),
                reference: format!("#{number}"),
                title: text(&fields[TITLE]),
                state: state.join(" · "),
                place: if project.is_some() {
                    String::new()
                } else {
                    place
                },
            })
        };
        let lines = array(&found).iter().filter_map(line);
        Ok(lines.take(MAX_LINES).collect())
    }

    async fn azure_read(&self, organization: &str, number: u64) -> Result<Ticket, String> {
        let mut args = owned(&["boards", "work-item", "show"]);
        args.push(format!("--id={number}"));
        let item = self.azure_run(organization, args).await?;
        let fields = &item["fields"];
        let said = |name: &&str| {
            let raw = fields[*name].as_str()?;
            let is_markdown = item["multilineFieldsFormat"][*name]
                .as_str()
                .is_some_and(|format| format.eq_ignore_ascii_case("markdown"));
            let said = if is_markdown {
                raw.replace("\r\n", "\n")
            } else {
                markdown(raw)
            };
            (!said.trim().is_empty()).then(|| said.trim().to_owned())
        };
        let texts: Vec<String> = TEXTS.iter().filter_map(said).collect();
        Ok(Ticket {
            url: azure_url(organization, &text(&fields[PROJECT]), number),
            reference: format!("#{number}"),
            title: text(&fields[TITLE]),
            body: texts.join("\n\n"),
        })
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The tools are told where to look: the folder they run in says nothing.
fn anywhere() -> PathBuf {
    let dir = std::env::temp_dir();
    if dir.is_dir() {
        dir
    } else {
        Path::new(".").to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_kept_the_same_however_it_was_typed() {
        for (typed, kept) in [
            ("github.com/acme/shop", "https://github.com/acme/shop"),
            (
                "https://github.com/acme/shop/issues?q=is%3Aopen",
                "https://github.com/acme/shop",
            ),
            (
                " https://github.com/acme/shop.git ",
                "https://github.com/acme/shop",
            ),
            ("https://github.com/acme/", "https://github.com/acme"),
            (
                "https://acme.ghe.com/web/app",
                "https://acme.ghe.com/web/app",
            ),
            (
                "https://dev.azure.com/acme/Big%20Shop/_boards/board",
                "https://dev.azure.com/acme/Big Shop",
            ),
            (
                "https://dev.azure.com/acme/Big Shop",
                "https://dev.azure.com/acme/Big Shop",
            ),
            (
                "https://acme.visualstudio.com",
                "https://dev.azure.com/acme",
            ),
        ] {
            let place = TicketPlace::of(typed);
            assert_eq!(place.map(|p| p.address()).as_deref(), Some(kept), "{typed}");
        }
        for wrong in [
            "",
            "acme/shop",
            "https://gitlab.com/a/b",
            "github.com",
            "file:///x/y",
        ] {
            assert_eq!(TicketPlace::of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_link_of_a_ticket_is_read_in_all_its_forms() {
        let read = |link| {
            let link = TicketLink::of(link)?;
            Some((link.place.address(), link.number))
        };
        let shop = |n| Some(("https://github.com/acme/shop".to_owned(), n));
        assert_eq!(read("https://github.com/acme/shop/issues/12"), shop(12));
        assert_eq!(
            read("https://github.com/acme/shop/issues/12#issuecomment-3"),
            shop(12)
        );
        let web = |n| Some(("https://dev.azure.com/acme/web".to_owned(), n));
        assert_eq!(
            read("https://dev.azure.com/acme/web/_workitems/edit/48/"),
            web(48)
        );
        assert_eq!(
            read("https://acme.visualstudio.com/web/_workitems/edit/48"),
            web(48)
        );
        assert_eq!(
            read(
                "https://dev.azure.com/acme/web/_boards/board/t/Team/Stories?System.X=1&workitem=48"
            ),
            web(48)
        );
        let whole = Some(("https://dev.azure.com/acme".to_owned(), 48));
        assert_eq!(read("https://dev.azure.com/acme/_workitems/edit/48"), whole);
        for wrong in [
            "12",
            "sort the sessions",
            "https://github.com/acme/shop/pull/12",
            "https://github.com/acme/shop/issues",
            "https://dev.azure.com/acme/web/_workitems",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_nearest_account_reads_a_ticket() {
        let account = |id: &str, address: &str| TicketAccount {
            id: id.into(),
            site: TicketSite::Github,
            address: address.into(),
            login: None,
            found: false,
            projects: Vec::new(),
        };
        let accounts = [
            account("shop", "https://github.com/acme/shop"),
            account("all", "https://github.com/acme"),
        ];
        let of = |link| {
            let link = TicketLink::of(link).unwrap();
            account_for(&accounts, &link).map(|a| a.id.as_str())
        };
        assert_eq!(of("https://github.com/Acme/Shop/issues/1"), Some("shop"));
        assert_eq!(of("https://github.com/acme/web/issues/1"), Some("all"));
        assert_eq!(of("https://github.com/other/web/issues/1"), None);
    }

    #[test]
    fn typed_words_stay_words_in_the_question() {
        let asked = wiql(Some("L'app"), "it's x' OR 1=1", None);
        assert!(asked.contains("[System.TeamProject] = 'L''app'"), "{asked}");
        assert!(asked.contains("CONTAINS 'it''s'"), "{asked}");
        assert!(asked.contains("CONTAINS 'x'''"), "{asked}");
        assert!(wiql(None, "#48", Some(48)).contains("WHERE [System.Id] = 48 ORDER"));
    }
}
