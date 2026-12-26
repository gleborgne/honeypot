//! What the reader of a document knows first: which version it is, what matters, what changed since
//! they read it, what they have to decide. A line without content does not exist.

use honeypot_client::board::{DocumentDetail, DocumentItem};
use honeypot_client::results::DocumentVersion;
use honeypot_core::DocumentKind;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::diff::Compared;
use super::questions::{QuestionCard, question_card};
use crate::board::at_words;
use crate::thread::author_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// "Plan", "Audit", "Report"; `None` for another kind.
    pub kind: Option<String>,
    /// "Version 3".
    pub version: String,
    /// "Dev, at 10:20".
    pub signed: String,
    /// "The code changed 3 times since".
    pub stale: Option<String>,
    /// An older version is shown.
    pub old: Option<OldVersion>,
    /// "Edit". `None` on an old version, or when HoneyPot does not answer.
    pub edit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldVersion {
    /// "You are reading an old version."
    pub text: String,
    /// "Go to version 3".
    pub go: String,
    pub newest: u32,
}

/// `versions`: those of the document, when they are known; `stale`: files of code written after
/// its last version ([`honeypot_client::TaskResult`]).
pub fn header(
    detail: &DocumentDetail,
    versions: &[DocumentVersion],
    stale: Option<u32>,
    cut: bool,
    now: Timestamp,
) -> Header {
    let newest = &detail.summary;
    let shown = detail.shown_version;
    let is_old = shown < newest.version;
    let version = versions.iter().find(|v| v.version == shown);
    let (by, at) = match version {
        Some(version) => (&version.by, version.at),
        None => (&newest.updated_by, newest.updated_at),
    };
    let kind = version.map_or(newest.kind, |version| version.kind);
    // Of an old version nobody told about, the author and the hour would be those of the last.
    let known = version.is_some() || !is_old;
    let signed = known.then(|| {
        trf(
            "ui.glance.said_by",
            &[("who", author_name(by)), ("when", at_words(at, now))],
        )
    });
    Header {
        kind: kind_key(kind).map(tr),
        version: version_text(shown),
        signed: signed.unwrap_or_default(),
        stale: stale.filter(|_| !is_old).and_then(stale_words),
        old: is_old.then(|| OldVersion {
            text: tr("ui.document.old"),
            go: trf(
                "ui.document.go_to",
                &[("version", newest.version.to_string())],
            ),
            newest: newest.version,
        }),
        edit: (!is_old && !cut).then(|| tr("ui.document.edit")),
    }
}

fn kind_key(kind: DocumentKind) -> Option<&'static str> {
    match kind {
        DocumentKind::Audit => Some("ui.glance.plan.audit"),
        DocumentKind::Plan => Some("ui.glance.plan.plan"),
        DocumentKind::Report => Some("ui.glance.plan.report"),
        DocumentKind::Other => None,
    }
}

fn version_text(version: u32) -> String {
    trf("ui.document.version", &[("version", version.to_string())])
}

/// "The code changed 3 times since"; `None` when it did not.
pub fn stale_words(changes: u32) -> Option<String> {
    (changes > 0).then(|| trn("ui.document.stale", changes))
}

// ------------------------------------------------------------ the versions

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionLine {
    pub version: u32,
    /// "Version 2".
    pub title: String,
    /// "Dev, yesterday at 18:12, your last reading".
    pub detail: String,
    pub shown: bool,
}

/// In the order of the service, the last one first.
pub fn version_lines(
    versions: &[DocumentVersion],
    detail: &DocumentDetail,
    now: Timestamp,
) -> Vec<VersionLine> {
    let line = |version: &DocumentVersion| {
        let when = at_words(version.at, now);
        let who = author_name(&version.by);
        let signed = trf("ui.glance.said_by", &[("who", who), ("when", when)]);
        let read = detail.summary.read_version == Some(version.version);
        VersionLine {
            version: version.version,
            title: version_text(version.version),
            detail: match read {
                true => format!("{signed}, {}", tr("ui.document.last_read")),
                false => signed,
            },
            shown: version.version == detail.shown_version,
        }
    };
    versions.iter().map(line).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparing {
    /// "compared with version 2, your last reading".
    pub text: String,
    /// "What changed".
    pub title: String,
    /// "Written by the concierge. 2 passages changed, 1 removed."
    pub detail: String,
    /// The sentence of the concierge.
    pub explained: Option<String>,
    pub leave: String,
    pub other: String,
}

/// The words around a comparison. `explained`: what the concierge says of it, when it says it.
pub fn comparing(
    detail: &DocumentDetail,
    with: u32,
    compared: &Compared,
    explained: Option<&str>,
) -> Comparing {
    let version = [("version", with.to_string())];
    let explained = explained.map(str::trim).filter(|text| !text.is_empty());
    let count = crate::board::full_stop(&compared.count);
    Comparing {
        text: match detail.summary.read_version == Some(with) {
            true => trf("ui.document.compared_with_read", &version),
            false => trf("ui.document.compared_with", &version),
        },
        title: tr("ui.document.what_changed"),
        detail: match explained {
            Some(_) => format!("{}. {count}", tr("ui.logbook.by_concierge")),
            None => count,
        },
        explained: explained.map(str::to_owned),
        leave: tr("ui.document.leave_comparison"),
        other: tr("ui.document.compare_other"),
    }
}

// ------------------------------------------------------------ the top box

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopBox {
    /// Under "In short".
    pub essential: Option<(String, String)>,
    pub since: Option<SinceRead>,
    pub decide: Option<ToDecide>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinceRead {
    /// "Since your last reading".
    pub title: String,
    /// The sentence of the concierge, else the count of what changed.
    pub text: String,
    /// "See the 3 changes".
    pub see: String,
    /// "since version 2".
    pub from: String,
    /// The version to compare with.
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToDecide {
    /// "To decide", or "Answered" once nothing is left.
    pub title: String,
    /// "1 left out of 2".
    pub left: Option<String>,
    /// The open ones first.
    pub cards: Vec<QuestionCard>,
}

/// `since`: the comparison with the version read last, once it is known. `None`: nothing to put in
/// the box, it does not exist.
pub fn top_box(
    detail: &DocumentDetail,
    since: Option<&Compared>,
    explained: Option<&str>,
    cut: bool,
    now: Timestamp,
) -> Option<TopBox> {
    let summary = &detail.summary;
    let is_old = detail.shown_version < summary.version;
    let essential = summary.summary.trim();
    let essential =
        (!essential.is_empty()).then(|| (tr("ui.document.essential"), essential.to_owned()));
    let read = summary.read_version.filter(|read| *read < summary.version);
    let since = since.filter(|compared| compared.changes > 0 && !is_old);
    let since = read.zip(since).map(|(version, compared)| {
        let explained = explained.map(str::trim).filter(|text| !text.is_empty());
        SinceRead {
            title: tr("ui.document.since_read"),
            text: match explained {
                Some(text) => text.to_owned(),
                None => crate::board::full_stop(&compared.count),
            },
            see: trn("ui.document.see_changes", compared.changes),
            from: trf(
                "ui.document.since_version",
                &[("version", version.to_string())],
            ),
            version,
        }
    });
    let decide = to_decide(detail, cut, now).filter(|_| !is_old);
    let top = TopBox {
        essential,
        since,
        decide,
    };
    (top != TopBox::default()).then_some(top)
}

fn to_decide(detail: &DocumentDetail, cut: bool, now: Timestamp) -> Option<ToDecide> {
    let place = (detail.summary.name.as_str(), detail.summary.title.as_str());
    let by = Some(&detail.summary.updated_by);
    let cards = detail.questions.iter();
    let mut cards: Vec<_> = cards
        .map(|asked| question_card(place, asked, by, cut, now))
        .collect();
    cards.sort_by_key(|card| !card.is_open());
    let (open, total) = (cards.iter().filter(|c| c.is_open()).count(), cards.len());
    (total > 0).then(|| ToDecide {
        title: tr(match open {
            0 => "ui.logbook.part.answered",
            _ => "ui.logbook.part.decide",
        }),
        left: (open > 0 && total > 1).then(|| {
            let numbers = [("n", open.to_string()), ("total", total.to_string())];
            trf("ui.document.left_to_decide", &numbers)
        }),
        cards,
    })
}

// ------------------------------------------------------------ the items of an old version

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tracking {
    /// As they were the day this version was published.
    #[default]
    AsPublished,
    Today,
}

/// "As published" and "Tracking of today", when both are known and an old version is shown.
pub fn tracking_choices(detail: &DocumentDetail) -> Option<[(Tracking, String); 2]> {
    let tracking = detail.tracking.as_ref()?;
    let is_old = detail.shown_version < detail.summary.version;
    (is_old && !(detail.items.is_empty() && tracking.items.is_empty())).then(|| {
        [
            (Tracking::AsPublished, tr("ui.document.as_published")),
            (Tracking::Today, tr("ui.document.tracking_today")),
        ]
    })
}

/// The items to draw. Without a choice, those of the document.
pub fn tracked_items(detail: &DocumentDetail, which: Tracking) -> &[DocumentItem] {
    let is_old = detail.shown_version < detail.summary.version;
    match &detail.tracking {
        // On the last version, today is the only answer.
        Some(tracking) if which == Tracking::Today || !is_old => &tracking.items,
        _ => &detail.items,
    }
}
