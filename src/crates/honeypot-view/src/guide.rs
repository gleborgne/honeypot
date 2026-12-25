//! The first-launch guide: who can work, on what, and which folders become projects.

use std::path::{Path, PathBuf};

use honeypot_client::HarnessHealth;
use honeypot_core::HarnessKind;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::viewmodel;
use honeypot_i18n::tr;

/// A folder used less than this ago is checked in advance.
const RECENT_DAYS: u64 = 30;

/// Folders shown before "See all".
pub const SHOWN: usize = 6;

/// What a harness can do for the person now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    Missing,
    SignedOut,
    Ready,
}

/// An unknown sign-in counts as ready: only a known "no" stops the person.
pub fn readiness(health: &HarnessHealth) -> Readiness {
    match (health.installed, health.logged_in) {
        (false, _) => Readiness::Missing,
        (true, Some(false)) => Readiness::SignedOut,
        (true, _) => Readiness::Ready,
    }
}

/// The harnesses that can work now, in the order of `health`.
pub fn ready(health: &[HarnessHealth]) -> Vec<String> {
    health
        .iter()
        .filter(|h| readiness(h) == Readiness::Ready)
        .map(|h| h.harness.clone())
        .collect()
}

/// Those of `ready` the concierge can run on.
pub fn for_concierge(ready: &[String]) -> Vec<String> {
    let able = |harness: &&String| {
        serde_json::from_value::<HarnessKind>(harness.as_str().into())
            .is_ok_and(HarnessKind::runs_concierge)
    };
    ready.iter().filter(able).cloned().collect()
}

/// The harness and the model of one of the two agents of the guide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub harness: String,
    /// `None`: the one the harness chooses.
    pub model: Option<String>,
}

impl Engine {
    /// The agent that writes code: a model that does it well, without using up the plan.
    pub fn main(harness: &str) -> Self {
        Self::with(harness, "sonnet")
    }

    /// The concierge reads often and little: the smallest model is enough.
    pub fn concierge(harness: &str) -> Self {
        Self::with(harness, "haiku")
    }

    fn with(harness: &str, claude_model: &str) -> Self {
        Self {
            harness: harness.to_owned(),
            model: (harness == "claude").then(|| claude_model.to_owned()),
        }
    }
}

/// The choice kept if its harness can still work, else the first one that can.
pub fn kept_or_first(
    current: Option<Engine>,
    ready: &[String],
    default: fn(&str) -> Engine,
) -> Option<Engine> {
    current
        .filter(|engine| ready.contains(&engine.harness))
        .or_else(|| ready.first().map(|harness| default(harness)))
}

/// A folder proposed as a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    /// "Claude Code, yesterday". Empty for a folder the person added.
    pub used: String,
    pub checked: bool,
}

impl Folder {
    /// A folder where an agent worked. `agent` is the name shown.
    pub fn found(path: PathBuf, agent: &str, used: Option<Timestamp>, now: Timestamp) -> Self {
        let recent = used.is_some_and(|at| days(at, now) <= RECENT_DAYS);
        Self {
            name: name(&path),
            used: match used {
                Some(at) => format!("{agent}, {}", when(at, now)),
                None => agent.to_owned(),
            },
            checked: recent,
            path,
        }
    }

    /// A folder the person chose.
    pub fn added(path: PathBuf) -> Self {
        Self {
            name: name(&path),
            used: String::new(),
            checked: true,
            path,
        }
    }
}

/// The last part of a path, else the whole path (`C:\`).
fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Whole days between the two dates, on this machine's calendar.
fn days(at: Timestamp, now: Timestamp) -> u64 {
    let day = |t: Timestamp| t.to_zoned_datetime(TimeZone::system()).date();
    day(at)
        .until(day(now))
        .map_or(0, |span| u64::try_from(span.get_days()).unwrap_or(0))
}

/// "today", "yesterday", "5 d".
fn when(at: Timestamp, now: Timestamp) -> String {
    match days(at, now) {
        0 => tr("ui.guide.projects.today"),
        1 => tr("ui.time.yesterday"),
        days => viewmodel::format_span(days * 24 * 3600),
    }
}

/// Puts a chosen folder on top, checked; one already in the list is only checked.
pub fn add(folders: &mut Vec<Folder>, path: PathBuf, same: impl Fn(&Path, &Path) -> bool) {
    match folders.iter_mut().find(|f| same(&f.path, &path)) {
        Some(folder) => folder.checked = true,
        None => folders.insert(0, Folder::added(path)),
    }
}

/// How many folders are checked.
pub fn checked(folders: &[Folder]) -> usize {
    folders.iter().filter(|f| f.checked).count()
}

/// How many rows are drawn: the first ones, and never a checked one hidden.
pub fn shown(folders: &[Folder], all: bool) -> usize {
    let last_checked = folders.iter().rposition(|f| f.checked).map_or(0, |i| i + 1);
    let shown = if all {
        folders.len()
    } else {
        SHOWN.max(last_checked)
    };
    // One row more takes the place of the button that would show it.
    if folders.len() <= shown + 1 {
        folders.len()
    } else {
        shown
    }
}

/// `name`, else `name-2`, `name-3`… until `taken` says no.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    (2..)
        .map(|n| format!("{name}-{n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(harness: &str, installed: bool, logged_in: Option<bool>) -> HarnessHealth {
        HarnessHealth {
            harness: harness.into(),
            program: harness.into(),
            installed,
            path: None,
            version: None,
            logged_in,
        }
    }

    fn folder(name: &str, checked: bool) -> Folder {
        Folder {
            checked,
            ..Folder::added(PathBuf::from(name))
        }
    }

    #[test]
    fn only_a_known_sign_out_stops_an_installed_harness() {
        let all = [
            health("claude", true, Some(false)),
            health("codex", true, Some(true)),
            health("pi", false, None),
            health("opencode", true, None),
        ];
        assert_eq!(ready(&all), ["codex", "opencode"]);
    }

    #[test]
    fn the_concierge_is_not_offered_a_harness_that_cannot_run_it() {
        let ready = ["antigravity", "codex", "opencode"].map(str::to_owned);
        assert_eq!(for_concierge(&ready), ["opencode"]);
        assert!(for_concierge(&ready[..2]).is_empty());
    }

    #[test]
    fn a_choice_stays_while_its_harness_can_work() {
        let ready = ["claude".to_owned(), "codex".to_owned()];
        let first = kept_or_first(None, &ready, Engine::concierge).unwrap();
        assert_eq!(first.model.as_deref(), Some("haiku"));
        let codex = Engine::main("codex");
        assert_eq!(codex.model, None);
        let kept = kept_or_first(Some(codex.clone()), &ready, Engine::main);
        assert_eq!(kept, Some(codex.clone()));
        let moved = kept_or_first(Some(codex), &ready[..1], Engine::main).unwrap();
        assert_eq!(moved, Engine::main("claude"));
        assert_eq!(kept_or_first(None, &[], Engine::main), None);
    }

    #[test]
    fn recent_folders_are_checked_in_advance() {
        let now: Timestamp = "2026-12-24T12:00:00Z".parse().unwrap();
        let found = |at: &str| {
            Folder::found(
                PathBuf::from("code/shop"),
                "Codex",
                Some(at.parse().unwrap()),
                now,
            )
        };
        let recent = found("2026-12-10T12:00:00Z");
        assert!(recent.checked);
        assert_eq!(recent.name, "shop");
        assert!(recent.used.starts_with("Codex, "));
        assert!(!found("2026-10-01T12:00:00Z").checked);
        let unknown = Folder::found(PathBuf::from("x"), "Codex", None, now);
        assert!(!unknown.checked && unknown.used == "Codex");
    }

    #[test]
    fn a_folder_is_added_once() {
        let mut folders = vec![folder("a", false)];
        let same = |a: &Path, b: &Path| a == b;
        add(&mut folders, PathBuf::from("a"), same);
        add(&mut folders, PathBuf::from("b"), same);
        assert_eq!(folders, [folder("b", true), folder("a", true)]);
        assert_eq!(checked(&folders), 2);
    }

    #[test]
    fn a_checked_folder_is_never_hidden() {
        let mut folders: Vec<_> = (0..12).map(|i| folder(&i.to_string(), i < 2)).collect();
        assert_eq!(shown(&folders, false), SHOWN);
        assert_eq!(shown(&folders, true), 12);
        folders[8].checked = true;
        assert_eq!(shown(&folders, false), 9);
        // No button for a single row more.
        assert_eq!(shown(&folders[..SHOWN + 1], false), SHOWN + 1);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["shop", "shop-2"];
        assert_eq!(free_name("shop", |n| taken.contains(&n)), "shop-3");
        assert_eq!(free_name("blog", |n| taken.contains(&n)), "blog");
    }
}
