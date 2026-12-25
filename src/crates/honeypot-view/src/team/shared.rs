//! A file several agents of the team change. HoneyPot told them: the human has nothing to do.

use honeypot_client::WhichVersions;
use honeypot_core::TeamChoice;
use honeypot_core::team_view::{MemberDown, SharedFile, TeamView, VersionsToSettle};
use honeypot_i18n::{tr, trf};

use super::compare::chose;
use super::names::{names_list, names_of};
use crate::board::{agent_name, at_words};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedCard {
    /// Drawn stronger, in front of `text`.
    pub path: String,
    /// "changes in two copies: Écran and Service."
    pub text: String,
    /// Who was told, when, and who unites the versions.
    pub detail: String,
    /// Reads the versions side by side. `None`: there is one version.
    pub compare: Option<Compare>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compare {
    pub label: String,
    /// "Compare the versions of src/Speakers.tsx": for a screen reader.
    pub spoken: String,
    pub which: WhichVersions,
}

/// A file with two versions the human must settle has its own card.
pub fn shared_cards(view: &TeamView) -> Vec<SharedCard> {
    let to_settle = |shared: &SharedFile| versions_of(view, shared).any(|v| v.open);
    let shared = view.shared.iter().filter(|shared| !to_settle(shared));
    shared.map(|shared| card(view, shared)).collect()
}

fn versions_of<'a>(
    view: &'a TeamView,
    shared: &'a SharedFile,
) -> impl DoubleEndedIterator<Item = &'a VersionsToSettle> {
    let versions = view.versions.iter();
    versions.filter(|v| v.repo == shared.file.repo && v.path == shared.file.path)
}

/// "You kept the version of Service.": the last word of the human on this file.
fn settled(view: &TeamView, versions: &VersionsToSettle) -> Option<String> {
    let name = |id: &Option<String>| {
        let id = id.as_deref()?;
        let member = view.agents.iter().find(|m| m.id == id);
        Some(agent_name(member.and_then(|m| m.label.as_deref()), id))
    };
    let choice = versions.choice.as_ref()?;
    Some(chose(
        choice,
        &[name(&versions.left), name(&versions.right)],
    ))
}

fn card(view: &TeamView, shared: &SharedFile) -> SharedCard {
    let file = &shared.file;
    let names = names_of(view, &file.agents);
    let count = file.agents.len();
    let text = match file.same_copy {
        true => tr("ui.team.shared.same_copy"),
        false => both_or_all("ui.team.shared.copies", count, Vec::new()),
    };
    let at = ("at", at_words(file.told_at, view.now));
    let told = both_or_all("ui.team.shared.told", count, vec![at]);
    let next = if file.same_copy {
        None
    } else if shared.united {
        Some("ui.team.shared.united")
    } else if leads(view) {
        Some("ui.team.shared.supervisor_unites")
    } else {
        Some("ui.team.shared.to_unite")
    };
    let next = next.map(|key| both_or_all(key, count, Vec::new()));
    let last = versions_of(view, shared).next_back();
    let chosen = last.filter(|_| !shared.united);
    let chosen = chosen.and_then(|versions| Some((versions, settled(view, versions)?)));
    let (which, next) = match chosen {
        Some((versions, words)) => (Some(versions.request.clone()), Some(words)),
        None => (None, next),
    };
    SharedCard {
        path: file.path.clone(),
        text: format!("{text} {}.", names_list(&names)),
        detail: [Some(told), next]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" "),
        compare: (!file.same_copy && !shared.united).then(|| Compare {
            label: tr("ui.team.compare"),
            spoken: trf("ui.team.compare.spoken", &[("path", file.path.clone())]),
            which: match which {
                Some(request) => WhichVersions::Request(request),
                None => WhichVersions::Shared {
                    execution: view.execution.clone(),
                    repo: file.repo.clone(),
                    path: file.path.clone(),
                    between: None,
                },
            },
        }),
    }
}

/// `{key}_two` for the usual two copies, `{key}` with their number for more.
fn both_or_all(key: &str, count: usize, mut args: Vec<(&str, String)>) -> String {
    let form = if count == 2 { "_two" } else { "" };
    args.push(("n", count.to_string()));
    trf(&format!("{key}{form}"), &args)
}

/// The supervisor is there to unite the versions: it did not fail.
pub(super) fn leads(view: &TeamView) -> bool {
    let back = |down: &MemberDown| down.what.choice == Some(TeamChoice::Restart);
    let mut leads = view.agents.iter().filter(|m| m.leads);
    !view.without_supervisor && leads.all(|m| m.down.as_ref().is_none_or(back))
}
