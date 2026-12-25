//! Two versions of a file that nobody but the human can unite.

use honeypot_client::{Decision, WhichVersions};
use honeypot_core::RequestId;
use honeypot_core::team_view::{TeamView, VersionsToSettle};
use honeypot_i18n::{tr, trf, trn};

use super::asked::{TeamAsk, team_ask};
use super::names::{hour_of, name_of, names_list};

/// Amber: the versions are compared, then settled, in the comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionsCard {
    pub request: RequestId,
    /// "Two versions of src/Speakers.tsx to choose from".
    pub title: String,
    /// "11:14".
    pub at: String,
    /// Who changed the same lines, and who waits for the choice.
    pub text: String,
    /// "Compare": the dark button.
    pub compare: String,
    pub which: WhichVersions,
    /// "Nothing is lost…"
    pub kept: String,
    /// "Then 2 other files."; the files are settled one at a time.
    pub more: Option<String>,
}

/// The same request in the queue of what waits, where only its words are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionsAsked {
    pub title: String,
    pub kept: String,
    pub compare: String,
    pub which: WhichVersions,
}

/// `None`: the request is about something else.
pub fn versions_asked(decision: &Decision) -> Option<VersionsAsked> {
    let TeamAsk::Versions { path } = team_ask(&decision.body)? else {
        return None;
    };
    Some(VersionsAsked {
        title: title(&path),
        kept: tr("ui.team.versions.kept"),
        compare: tr("ui.team.compare"),
        which: WhichVersions::Request(decision.id.clone()),
    })
}

/// The file to settle now, the oldest one first.
pub fn versions_card(view: &TeamView) -> Option<VersionsCard> {
    let mut open = view.versions.iter().filter(|v| v.open);
    let first = open.next()?;
    let more = open.count();
    let next = match first.alone {
        true => "ui.team.versions.alone",
        false => "ui.team.versions.supervisor_waits",
    };
    let wrote = same_lines(
        first.left.as_deref().map(|id| name_of(view, id)),
        first.right.as_deref().map(|id| name_of(view, id)),
    );
    Some(VersionsCard {
        request: first.request.clone(),
        title: title(&first.path),
        at: hour_of(first.found_at, view.now),
        text: format!("{wrote} {}", tr(next)),
        compare: tr("ui.team.compare"),
        which: which(first),
        kept: tr("ui.team.versions.kept"),
        more: (more > 0).then(|| trn("ui.team.versions.more", more)),
    })
}

fn which(versions: &VersionsToSettle) -> WhichVersions {
    WhichVersions::Request(versions.request.clone())
}

/// "Two versions of src/Speakers.tsx to choose from".
pub(super) fn title(path: &str) -> String {
    trf("ui.team.versions.title", &[("path", path.to_owned())])
}

/// "Écran and Service changed the same lines." A side without an author is what the run has.
pub(super) fn same_lines(left: Option<String>, right: Option<String>) -> String {
    match (left, right) {
        (Some(left), Some(right)) if left != right => trf(
            "ui.team.versions.same_lines",
            &[("names", names_list(&[left, right]))],
        ),
        (Some(one), _) | (None, Some(one)) => {
            trf("ui.team.versions.same_lines_as_run", &[("name", one)])
        }
        (None, None) => tr("ui.team.versions.same_lines_plain"),
    }
}
