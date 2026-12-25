//! The other machines the agents work on: where the app reaches them, and what the screens say of
//! one that answers, that is silent, or that cannot be used.

use std::time::Instant;

use honeypot_client::Counters;
use honeypot_client::launch_preview::LaunchRepo;
use honeypot_client::link::{LinkState, LinkView};
use honeypot_client::machine::Trouble;
use honeypot_core::accounts::AccountsView;
use honeypot_core::{MachineId, ProjectId};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::viewmodel::{format_span, local_clock, seconds_since};

/// A machine the person added. Its key is kept apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: MachineId,
    /// The name the person gives it.
    pub name: String,
    /// This side of the tunnel: `http://127.0.0.1:7421`.
    pub url: String,
    /// `windows`, `macos`, `linux`…
    #[serde(default)]
    pub os: String,
}

/// Why an address cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadAddress {
    Empty,
    /// Without a port, nobody knows which tunnel it is.
    NoPort,
    /// The service talks in clear and lets its caller run commands: only this computer, and so a
    /// tunnel, may reach it.
    NotLocal,
    Unreadable,
}

impl BadAddress {
    pub fn text(self) -> String {
        tr(match self {
            Self::Empty => "ui.machines.address.empty",
            Self::NoPort => "ui.machines.address.no_port",
            Self::NotLocal => "ui.machines.address.not_local",
            Self::Unreadable => "ui.machines.address.unreadable",
        })
    }
}

/// The address of a tunnel as the person writes it (`7421`, `localhost:7421`,
/// `http://127.0.0.1:7421/`), as the client takes it.
pub fn tunnel_address(text: &str) -> Result<String, BadAddress> {
    let text = text.trim().trim_end_matches('/');
    if text.is_empty() {
        return Err(BadAddress::Empty);
    }
    let port_of = |port: &str| {
        let port = port.parse::<u16>().ok().filter(|port| *port > 0);
        port.ok_or(BadAddress::Unreadable)
    };
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(format!("http://127.0.0.1:{}", port_of(text)?));
    }
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return Err(BadAddress::NotLocal),
        None => text,
    };
    if rest.contains(['/', '@', ' ', '?', '#']) {
        return Err(BadAddress::Unreadable);
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => (host, Some(port)),
        _ => (rest, None),
    };
    if host != "127.0.0.1" && !host.eq_ignore_ascii_case("localhost") {
        return Err(BadAddress::NotLocal);
    }
    let port = port_of(port.ok_or(BadAddress::NoPort)?)?;
    Ok(format!("http://127.0.0.1:{port}"))
}

/// "Linux", "macOS"…
pub fn os_name(os: &str) -> String {
    match os {
        "windows" => "Windows".into(),
        "macos" => "macOS".into(),
        "linux" => "Linux".into(),
        other => other.to_owned(),
    }
}

/// Agents at work and how many a machine takes at once, all tools together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Places {
    pub used: u32,
    pub total: u32,
}

pub fn places(counters: &Counters) -> Places {
    let sum = |of: fn(&honeypot_client::HarnessUsage) -> u32| counters.harnesses.iter().map(of);
    Places {
        used: sum(|h| h.used).sum(),
        total: sum(|h| h.total).sum(),
    }
}

impl Places {
    /// "3 sur 8".
    pub fn at_work(self) -> String {
        trf(
            "ui.machines.at_work",
            &[
                ("used", self.used.to_string()),
                ("total", self.total.to_string()),
            ],
        )
    }

    /// "5 places libres sur 8"; `None` when the machine did not say how many it takes.
    pub fn free(self) -> Option<String> {
        let free = self.total.saturating_sub(self.used);
        let key = if free == 1 {
            "ui.machines.free.one"
        } else {
            "ui.machines.free.other"
        };
        (self.total > 0).then(|| {
            trf(
                key,
                &[("n", free.to_string()), ("total", self.total.to_string())],
            )
        })
    }
}

/// "Claude Code, Codex": the tools an agent can use there. `None`: it did not say, or none.
pub fn tools(accounts: &AccountsView) -> Option<String> {
    let ready = accounts
        .harnesses
        .iter()
        .filter(|h| h.external.is_some() || h.accounts.iter().any(|a| a.signed_in != Some(false)));
    let names: Vec<_> = ready
        .map(|h| crate::gauge::harness_name(h.harness))
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// How the state of a machine is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Ready,
    /// The person has something to do: update, give the key again…
    ToFix,
    /// Out of reach for now.
    Silent,
}

pub fn look(view: &LinkView) -> Look {
    match &view.state {
        LinkState::Ready => Look::Ready,
        LinkState::Connecting | LinkState::Broken(Trouble::Silent) => Look::Silent,
        LinkState::Broken(_) => Look::ToFix,
    }
}

/// "Prête", "À mettre à jour", "Vue à 14 h 06".
pub fn state_word(view: &LinkView) -> String {
    match &view.state {
        LinkState::Ready => tr("ui.machines.state.ready"),
        LinkState::Connecting => tr("ui.machines.state.connecting"),
        LinkState::Broken(trouble) => match trouble {
            Trouble::Silent => match view.heard {
                Some(at) => trf("ui.machines.state.seen", &[("time", local_clock(at))]),
                None => tr("ui.machines.state.silent"),
            },
            Trouble::KeyRefused => tr("ui.machines.state.key"),
            Trouble::ServiceTooOld(_) => tr("ui.machines.state.update"),
            Trouble::AppTooOld(_) => tr("ui.machines.state.update_app"),
            Trouble::OtherMachine(_) => tr("ui.machines.state.other"),
        },
    }
}

/// Why nothing can be started there now: under its name in the list of the machines. `None`: it
/// can.
pub fn why_not(view: &LinkView, now: Timestamp) -> Option<String> {
    Some(match &view.state {
        LinkState::Ready => return None,
        LinkState::Connecting => tr("ui.machines.state.connecting"),
        LinkState::Broken(trouble) => match (trouble, view.heard) {
            (Trouble::Silent, Some(at)) => trf(
                "ui.machines.why.silent_since",
                &[("span", format_span(seconds_since(at, now)))],
            ),
            (Trouble::Silent, None) => tr("ui.machines.why.silent"),
            (Trouble::KeyRefused, _) => tr("ui.machines.why.key"),
            (Trouble::ServiceTooOld(_), _) => tr("ui.machines.why.update"),
            (Trouble::AppTooOld(_), _) => tr("ui.machines.why.update_app"),
            (Trouble::OtherMachine(name), _) => {
                trf("ui.machines.why.other", &[("other", name.clone())])
            }
        },
    })
}

/// "atelier ne répond plus depuis 3 min", or what else is wrong with it. `None`: it answers, or
/// was not looked at yet.
pub fn trouble_line(name: &str, view: &LinkView, now: Timestamp) -> Option<String> {
    let trouble = view.trouble()?;
    let mut args = vec![("name", name.to_owned())];
    let key = match (trouble, view.heard) {
        (Trouble::Silent, Some(at)) => {
            args.push(("span", format_span(seconds_since(at, now))));
            "ui.machines.line.silent_since"
        }
        (Trouble::Silent, None) => "ui.machines.line.silent",
        (Trouble::KeyRefused, _) => "ui.machines.line.key",
        (Trouble::ServiceTooOld(_), _) => "ui.machines.line.update",
        (Trouble::AppTooOld(_), _) => "ui.machines.line.update_app",
        (Trouble::OtherMachine(other), _) => {
            args.push(("other", other.clone()));
            "ui.machines.line.other"
        }
    };
    Some(trf(key, &args))
}

/// "Sa tâche est montrée telle qu'elle était à 14 h 06." `None`: it shows none.
pub fn shown_as_of(view: &LinkView, tasks: usize) -> Option<String> {
    let at = view.heard.filter(|_| tasks > 0)?;
    let key = if tasks == 1 {
        "ui.machines.shown.one"
    } else {
        "ui.machines.shown.other"
    };
    Some(trf(key, &[("time", local_clock(at))]))
}

/// "Dernière nouvelle à 14 h 06", on what a silent machine still shows.
pub fn last_news(view: &LinkView) -> Option<String> {
    let at = view.heard?;
    Some(trf("ui.machines.last_news", &[("time", local_clock(at))]))
}

/// What the person can do about it, on the page of the machines.
pub fn trouble_help(view: &LinkView) -> Option<String> {
    match view.trouble()? {
        Trouble::Silent => Some(tr("ui.machines.add.silent_help")),
        Trouble::KeyRefused => Some(tr("ui.machines.page.key_help")),
        Trouble::ServiceTooOld(_) | Trouble::AppTooOld(_) | Trouble::OtherMachine(_) => None,
    }
}

/// When it is looked at again. `None` while it answers.
pub fn next_look(view: &LinkView) -> Option<String> {
    let left = view.next_try?.saturating_duration_since(Instant::now());
    Some(next_try(left.as_secs()))
}

/// "Nouvel essai dans 20 s."
pub fn next_try(seconds: u64) -> String {
    trf(
        "ui.machines.next_try",
        &[("span", format_span(seconds.max(1)))],
    )
}

/// What stands in the way of adding this machine: it is this one, or it is already there.
pub fn already_known(
    found: &MachineId,
    here: Option<&MachineId>,
    added: &[Profile],
) -> Option<String> {
    if here == Some(found) {
        return Some(tr("ui.machines.add.this_one"));
    }
    let known = added.iter().find(|p| p.id == *found)?;
    Some(trf(
        "ui.machines.add.already",
        &[("name", known.name.clone())],
    ))
}

/// The project chosen here, on another machine: kept when it has one of the same name. (Matching
/// them by their Git address is a later step.)
pub fn same_project(chosen: &[ProjectId], there: &[ProjectId]) -> Vec<ProjectId> {
    let kept = chosen.iter().filter(|id| there.contains(id));
    kept.cloned().collect()
}

/// Under the name of a machine that answers, in the list of the machines of a new task: "Linux. Le
/// projet y est déjà".
pub fn where_line(os: &str, chosen: &[ProjectId], there: &[ProjectId]) -> String {
    let key = if chosen.is_empty() {
        "ui.machines.where.no_project"
    } else if chosen.iter().all(|id| there.contains(id)) {
        "ui.machines.where.project_there"
    } else {
        "ui.machines.where.project_missing"
    };
    trf(key, &[("os", os_name(os))])
}

/// "dev y est prêt, 5 places libres sur 8", before a launch there.
pub fn ready_line(agent: &str, places: Places) -> String {
    let mut args = vec![("agent", agent.to_owned())];
    let key = match places.free() {
        Some(free) => {
            args.push(("free", free));
            "ui.machines.before.agent_places"
        }
        None => "ui.machines.before.agent",
    };
    trf(key, &args)
}

/// The commit the agent starts from there, one line for each repository; one line for all when
/// the machine does not say.
pub fn start_lines(name: &str, repos: &[LaunchRepo]) -> Vec<String> {
    let unknown = || trf("ui.machines.before.unknown", &[("name", name.to_owned())]);
    if repos.iter().any(|repo| repo.commit.is_none()) || repos.is_empty() {
        return vec![unknown()];
    }
    let line = |repo: &LaunchRepo| {
        let branch = repo.branch.clone();
        let mut args = vec![
            (
                "branch",
                branch.unwrap_or_else(|| tr("ui.machines.before.detached")),
            ),
            ("commit", repo.commit.clone().unwrap_or_default()),
        ];
        let key = if repos.len() > 1 {
            args.push(("repo", repo.name.clone()));
            "ui.machines.before.from_repo"
        } else {
            "ui.machines.before.from"
        };
        trf(key, &args)
    };
    repos.iter().map(line).collect()
}

#[cfg(test)]
mod tests;
