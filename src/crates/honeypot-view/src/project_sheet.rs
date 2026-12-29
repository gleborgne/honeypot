//! The sheet of a project (spec §9): its pages, what waits for the user in it, and the words of
//! each line. The screen draws what is worked out here.

use honeypot_core::project_conversation::ConversationView;
use honeypot_core::project_memory::{FactProposal, ProjectMemory};
use honeypot_core::project_overview::ProjectOverview;
use honeypot_core::pull_request::ProjectPulls;
use honeypot_core::repeat::ProjectRepeats;
use honeypot_core::{ProjectId, ProjectTree};
use honeypot_i18n::{tr, trf};

use crate::style::AppIcon;

pub mod overview;
pub mod pulls;
pub mod rhythm;
pub mod talk;

/// The pages of the sheet, in the order of its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Page {
    #[default]
    Overview,
    Talk,
    Memory,
    Pulls,
    Planned,
}

impl Page {
    pub const ALL: [Self; 5] = [
        Self::Overview,
        Self::Talk,
        Self::Memory,
        Self::Pulls,
        Self::Planned,
    ];

    /// In the ids of the elements and in the names of the demo screens.
    pub fn name(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Talk => "talk",
            Self::Memory => "memory",
            Self::Pulls => "pulls",
            Self::Planned => "planned",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.name() == name)
    }

    pub fn label(self) -> String {
        tr(&format!("ui.sheet.page.{}", self.name()))
    }

    pub fn icon(self) -> AppIcon {
        match self {
            Self::Overview => AppIcon::Overview,
            Self::Talk => AppIcon::Chat,
            Self::Memory => AppIcon::Memory,
            Self::Pulls => AppIcon::PullRequest,
            Self::Planned => AppIcon::Clock,
        }
    }
}

/// What the service said of the project. `None`: not read yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub overview: Option<ProjectOverview>,
    pub memory: Option<ProjectMemory>,
    pub pulls: Option<ProjectPulls>,
    pub repeats: Option<ProjectRepeats>,
    pub talk: Option<ConversationView>,
}

impl Sheet {
    /// The facts the user has not judged.
    pub fn to_check(&self) -> impl Iterator<Item = &FactProposal> {
        let memory = self.memory.iter();
        memory.flat_map(|m| m.proposals.iter().filter(|p| !p.refused))
    }

    /// What waits for the user in a page, said beside its name.
    pub fn badge(&self, page: Page) -> usize {
        match page {
            Page::Memory => self.to_check().count(),
            Page::Pulls => self.pulls.as_ref().map_or(0, ProjectPulls::waiting),
            _ => 0,
        }
    }
}

/// "Project, in the group Perso".
pub fn place(tree: &ProjectTree, project: &ProjectId) -> String {
    let group = tree.placed.get(project).and_then(|group| tree.name(group));
    match group {
        Some(group) => trf("ui.sheet.in_group", &[("group", group.to_owned())]),
        None => tr("ui.sheet.project"),
    }
}

/// "dev", or "You" when no agent wrote it, and when.
pub fn signed(author: Option<&str>, at: Option<jiff::Timestamp>, now: jiff::Timestamp) -> String {
    let who = author.map_or_else(|| tr("ui.sheet.you"), str::to_owned);
    match at {
        Some(at) => format!("{who}, {}", crate::viewmodel::day_words(at, now)),
        None => who,
    }
}

/// "3.2 KB", "2.4 MB".
pub fn size_words(bytes: u64) -> String {
    let (n, unit) = match bytes {
        0..1_000_000 => (bytes as f64 / 1_000., "ui.sheet.size.kb"),
        _ => (bytes as f64 / 1_000_000., "ui.sheet.size.mb"),
    };
    let text = if n < 10. {
        format!("{:.1}", n.max(0.1))
    } else {
        format!("{n:.0}")
    };
    let point = tr("ui.sheet.size.point");
    trf(unit, &[("n", text.replace('.', &point))])
}

#[cfg(test)]
mod tests;
