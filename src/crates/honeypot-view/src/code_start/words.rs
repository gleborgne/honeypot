//! What the launch box says of the code the agent starts from.

use honeypot_config::single_agent;
use honeypot_core::code::CodeCommit;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::{BranchKind, BranchRow, From, Old, Plan, RepoPlan};
use crate::machines::Places;
use crate::style::AppIcon;
use crate::text_search;
use crate::viewmodel::day_words;

/// Commits listed one by one; the line above says how many there are.
const LISTED: usize = 5;
/// Branches in the menu at once: the search finds the others.
const ROWS: usize = 50;

/// A line with its explanation under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub detail: String,
}

/// How a line is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warning,
    Problem,
}

fn arg(name: &'static str, value: &str) -> (&'static str, String) {
    (name, value.to_owned())
}

/// `28e7a53`.
fn short(commit: &CodeCommit) -> String {
    commit.id.chars().take(7).collect()
}

/// "Le projet honeypot et l'agent dev y sont prêts, 5 places libres sur 8".
pub fn ready_line(projects: &[String], orchestration: &str, places: Places) -> String {
    let key = match (projects.len(), single_agent(orchestration)) {
        (1, Some(_)) => "ui.machines.code.ready.agent",
        (1, None) => "ui.machines.code.ready.recipe",
        (_, Some(_)) => "ui.machines.code.ready.projects_agent",
        (_, None) => "ui.machines.code.ready.projects_recipe",
    };
    let who = single_agent(orchestration).unwrap_or(orchestration);
    let line = trf(
        key,
        &[("projects", projects.join(", ")), ("who", who.to_owned())],
    );
    match places.free() {
        Some(free) => format!("{line}, {free}"),
        None => line,
    }
}

/// Under the branch, when there is one repository: which commit that is, and how it goes there.
pub fn start_detail(repo: &RepoPlan, name: &str, sends: bool, now: Timestamp) -> String {
    let machine = arg("name", name);
    let site = match &repo.site {
        Some(site) => site.clone(),
        None => tr("ui.machines.code.online_repo"),
    };
    match &repo.from {
        From::Online { .. } if sends && repo.can_send() => {
            trf("ui.machines.code.from.sent", &[machine, ("site", site)])
        }
        From::Online { commit, .. } => {
            let id = ("commit", short(commit));
            match commit.at {
                Some(at) => {
                    let when = ("when", day_words(at, now));
                    let key = "ui.machines.code.from.online";
                    trf(key, &[id, when, machine, ("site", site)])
                }
                None => {
                    let key = "ui.machines.code.from.online_undated";
                    trf(key, &[id, machine, ("site", site)])
                }
            }
        }
        From::OnlyHere { .. } => trf("ui.machines.code.from.only_here", &[machine]),
        From::OldCopy { why, .. } => match no_online(why) {
            Some(why) => format!("{why}. {}", old_copy(repo, now)),
            None => old_copy(repo, now),
        },
    }
}

/// `None`: the machine has no access to it, said on its own.
fn no_online(why: &Old) -> Option<String> {
    match why {
        Old::NoRemote => Some(tr("ui.machines.code.state.no_remote")),
        Old::Empty => Some(tr("ui.machines.code.state.empty")),
        Old::Refused(_) => None,
    }
}

/// "main, commit 91c04de, qui date du 19 décembre. Il manque 14 commits."
fn old_copy(repo: &RepoPlan, now: Timestamp) -> String {
    let From::OldCopy {
        branch,
        head,
        missing,
        ..
    } = &repo.from
    else {
        return String::new();
    };
    let Some(head) = head else {
        return tr("ui.machines.code.old.unknown");
    };
    let branch = branch.clone();
    let branch = branch.unwrap_or_else(|| tr("ui.machines.before.detached"));
    let mut args = vec![("branch", branch), ("commit", short(head))];
    let key = match head.at {
        Some(at) => {
            args.push(("when", day_words(at, now)));
            "ui.machines.code.old.commit"
        }
        None => "ui.machines.code.old.commit_undated",
    };
    let line = trf(key, &args);
    match missing.filter(|n| *n > 0) {
        Some(n) => format!("{line} {}", trn("ui.machines.code.old.missing", n)),
        None => line,
    }
}

/// The last column of the table, when there are several repositories.
pub fn repo_state(repo: &RepoPlan, sends: bool, now: Timestamp) -> (Tone, String) {
    let when = |at: Option<Timestamp>| at.map(|at| ("when", day_words(at, now)));
    match (&repo.from, &repo.own) {
        (From::Online { .. }, Some(_)) if sends && repo.can_send() => {
            (Tone::Good, tr("ui.machines.code.state.sent"))
        }
        (From::Online { .. }, Some(own)) => {
            (Tone::Warning, trn("ui.machines.code.state.own", own.count))
        }
        (From::Online { commit, .. }, None) => (
            Tone::Good,
            match when(commit.at) {
                Some(when) => trf("ui.machines.code.state.online", &[when]),
                None => tr("ui.machines.code.state.online_undated"),
            },
        ),
        (From::OnlyHere { .. }, _) => (Tone::Warning, tr("ui.machines.code.state.only_here")),
        (From::OldCopy { why, head, .. }, _) => {
            let at = when(head.as_ref().and_then(|head| head.at));
            let Some(why) = no_online(why) else {
                return (Tone::Problem, tr("ui.machines.code.state.refused"));
            };
            let line = match at {
                Some(when) => trf("ui.machines.code.state.stays", &[("why", why), when]),
                None => why,
            };
            (Tone::Warning, line)
        }
    }
}

impl RepoPlan {
    fn can_send(&self) -> bool {
        self.own.as_ref().is_some_and(|own| own.push.is_some())
    }
}

/// "2 commits sont seulement sur ce PC", with one repository.
pub fn own_line(repo: &RepoPlan, name: &str) -> Option<Said> {
    let own = repo.own.as_ref()?;
    let detail = if own.push.is_some() {
        "ui.machines.code.own.detail"
    } else {
        "ui.machines.code.own.diverged"
    };
    Some(Said {
        text: trn("ui.machines.code.own", own.count),
        detail: trf(
            detail,
            &[
                ("n", own.count.to_string()),
                arg("name", name),
                arg("branch", repo.branch().unwrap_or_default()),
            ],
        ),
    })
}

/// `(7be2f19, Chemins longs sous Windows)`, and how many are not listed.
pub fn own_commits(repo: &RepoPlan) -> (Vec<(String, String)>, Option<String>) {
    let Some(own) = &repo.own else {
        return (Vec::new(), None);
    };
    let listed: Vec<_> = (own.commits.iter().take(LISTED))
        .map(|commit| (short(commit), commit.title.clone()))
        .collect();
    let left = own.count.saturating_sub(listed.len() as u32);
    let more = (left > 0).then(|| trn("ui.machines.code.own.more", left));
    (listed, more)
}

/// The two ways to leave: with the commits of this computer, or without. `None`: there are none
/// it can put online.
pub fn ways(plan: &Plan, name: &str) -> Option<(Said, Said)> {
    let repos: Vec<&RepoPlan> = plan.sendable().collect();
    let first = repos.first()?;
    let count: u32 = (repos.iter())
        .filter_map(|repo| repo.own.as_ref())
        .map(|own| own.count)
        .sum();
    let names: Vec<&str> = repos.iter().map(|repo| repo.name.as_str()).collect();
    let alone = plan.repos.len() == 1;
    let args = [
        arg("name", name),
        arg("branch", first.branch().unwrap_or_default()),
        ("repos", names.join(", ")),
        ("n", count.to_string()),
    ];
    let said = |key: &str| trf(&format!("ui.machines.code.{key}"), &args);
    let send = if alone { "send" } else { "send_from" };
    let send_detail = if repos.len() == 1 {
        "send_detail"
    } else {
        "send_detail_many"
    };
    Some((
        Said {
            text: said(send),
            detail: said(send_detail),
        },
        Said {
            text: said("without"),
            detail: tr("ui.machines.code.without_detail"),
        },
    ))
}

/// The machine cannot reach an online repository: what to do, and what git said.
pub fn refusal(plan: &Plan, name: &str) -> Option<Said> {
    let first = plan.refused().next()?;
    let site = match &first.site {
        Some(site) => site.clone(),
        None => tr("ui.machines.code.online_repo"),
    };
    let text = if plan.repos.len() == 1 {
        trf("ui.machines.code.refused", &[arg("name", name)])
    } else {
        let names: Vec<&str> = plan.refused().map(|repo| repo.name.as_str()).collect();
        trf(
            "ui.machines.code.refused_repos",
            &[arg("name", name), ("repos", names.join(", "))],
        )
    };
    let why = first.refusal().filter(|why| !why.is_empty());
    let mut detail = trf("ui.machines.code.refused_help", &[("site", site)]);
    if let Some(why) = why {
        detail = format!(
            "{detail} {}",
            trf("ui.machines.code.refused_why", &[arg("why", why)])
        );
    }
    Some(Said { text, detail })
}

/// What starting from the old copies means, one line for each repository refused.
pub fn as_is_lines(plan: &Plan, now: Timestamp) -> Vec<String> {
    let alone = plan.repos.len() == 1;
    let line = |repo: &RepoPlan| match alone {
        true => old_copy(repo, now),
        false => trf(
            "ui.machines.code.old.of_repo",
            &[arg("repo", &repo.name), ("line", old_copy(repo, now))],
        ),
    };
    plan.refused().map(line).collect()
}

/// "3 fichiers modifiés resteront ici". `None`: every file is in a commit.
pub fn changed_line(plan: &Plan) -> Option<Said> {
    let n = plan.changed_files();
    (n > 0).then(|| Said {
        text: trn("ui.machines.code.changed", n),
        detail: trn("ui.machines.code.changed_detail", n),
    })
}

/// One line of the menu of the branches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRow {
    pub icon: AppIcon,
    pub name: String,
    pub what: String,
    pub right: String,
    pub chosen: bool,
}

/// The branches with every word of `query`, and how many are not listed.
pub fn menu_rows(branches: &[BranchRow], query: &str, now: Timestamp) -> (Vec<MenuRow>, usize) {
    let words: Vec<&str> = query.split_whitespace().collect();
    let found: Vec<&BranchRow> = (branches.iter())
        .filter(|branch| {
            let has = |word: &&str| text_search::find(&branch.name, word).is_some();
            words.iter().all(has)
        })
        .collect();
    let left = found.len().saturating_sub(ROWS);
    let rows = found.into_iter().take(ROWS).map(|b| menu_row(b, now));
    (rows.collect(), left)
}

fn menu_row(branch: &BranchRow, now: Timestamp) -> MenuRow {
    let (icon, what) = match branch.kind {
        BranchKind::Usual => (AppIcon::Branch, "usual"),
        BranchKind::Mine => (AppIcon::Branch, "mine"),
        BranchKind::OnlyHere(_) => (AppIcon::Laptop, "only_here"),
        BranchKind::OnlineOnly => (AppIcon::Branch, "online_only"),
    };
    let right = match (branch.kind, branch.at) {
        (BranchKind::OnlyHere(0), _) => String::new(),
        (BranchKind::OnlyHere(n), _) => trn("ui.machines.code.commits", n),
        (_, Some(at)) => trf(
            "ui.machines.code.branch.online_when",
            &[("when", day_words(at, now))],
        ),
        (_, None) => tr("ui.machines.code.branch.online"),
    };
    MenuRow {
        icon,
        name: branch.name.clone(),
        what: tr(&format!("ui.machines.code.branch.{what}")),
        right,
        chosen: branch.chosen,
    }
}
