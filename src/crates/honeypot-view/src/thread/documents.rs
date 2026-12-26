//! The points a document shows: filters, counts, and who did what.

use honeypot_client::board::{Author, DocumentItem};
use honeypot_core::{Actor, ItemCounts, ItemStatus};
use honeypot_i18n::{tr, trf, trn};

use super::one_line;

/// The points a document shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemFilter {
    #[default]
    All,
    /// Done, and nobody checked yet.
    ToVerify,
    Open,
}

impl ItemFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::ToVerify, Self::Open];

    pub fn keeps(self, status: ItemStatus) -> bool {
        match self {
            Self::All => true,
            Self::ToVerify => status == ItemStatus::Done,
            Self::Open => matches!(status, ItemStatus::Todo | ItemStatus::Doing),
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::All => "ui.thread.items.all",
            Self::ToVerify => "ui.thread.items.to_verify",
            Self::Open => "ui.thread.items.open",
        }
    }
}

/// "6 handled out of 9".
pub fn handled_text(counts: &ItemCounts) -> String {
    trf(
        "ui.thread.items.handled",
        &[
            ("done", counts.handled().to_string()),
            ("total", counts.total.to_string()),
        ],
    )
}

/// "6 handled out of 9, 3 verified, 2 to verify", without the counts that are zero.
pub fn counts_text(counts: &ItemCounts) -> String {
    let checked = [
        ("ui.thread.items.verified_count", counts.verified),
        ("ui.thread.items.to_verify_count", counts.done),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(key, n)| trn(key, n).to_string());
    std::iter::once(handled_text(counts))
        .chain(checked)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn author_name(author: &Author) -> String {
    match &author.actor {
        Actor::Human => tr("ui.thread.you"),
        Actor::Concierge => tr("ui.thread.concierge"),
        Actor::Agent(agent) => author
            .label
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| honeypot_client::board::spoken(&agent.agent)),
    }
}

/// Who did what on a point: "Verified by Lot 1, reviews", "Dropped: too small a gain".
pub fn item_note(item: &DocumentItem) -> String {
    let who = |status: ItemStatus| {
        item.log
            .iter()
            .rev()
            .find(|l| l.status == Some(status))
            .map(|l| author_name(&l.by))
    };
    let by = |key: &str, name: Option<String>| {
        name.map(|name| trf(key, &[("name", name)]).to_string())
            .unwrap_or_default()
    };
    let doer = || item.done_by.as_ref().or(item.agent.as_ref());
    match item.status {
        ItemStatus::Verified => by("ui.thread.items.by.verified", who(ItemStatus::Verified)),
        ItemStatus::Done => by("ui.thread.items.by.done", doer().map(author_name)),
        ItemStatus::Doing => by(
            "ui.thread.items.by.doing",
            item.agent.as_ref().map(author_name),
        ),
        ItemStatus::Dropped => item
            .log
            .iter()
            .rev()
            .find(|l| l.status == Some(ItemStatus::Dropped))
            .and_then(|l| l.text.clone())
            .map(|text| trf("ui.thread.items.by.dropped", &[("why", one_line(&text))]))
            .unwrap_or_default(),
        ItemStatus::Todo => String::new(),
    }
}
