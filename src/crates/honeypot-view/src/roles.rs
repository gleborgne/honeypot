//! The model of each role of a team (spec §4 "A model per role"): how a model is called, and the
//! page of the settings.

use honeypot_client::{RoleView, RolesView};
use honeypot_core::HarnessKind;
use honeypot_core::roles::{RoleFallback, RoleModel, TeamRole};
use honeypot_i18n::{tr, trf};

use crate::catalog_draft::HARNESSES;
use crate::engine_choice::effort_key;
use crate::gauge::harness_name;

/// `opus` as a name: "Opus". The word of the harness when it is a full identifier.
fn model_word(model: &str) -> String {
    if let Some(version) = model.strip_prefix("gpt") {
        return format!("GPT{version}");
    }
    match model.contains(['-', '/', ':', '.']) {
        true => model.to_owned(),
        false => crate::board::upper_first(model),
    }
}

fn parts(model: &RoleModel) -> Vec<String> {
    let mut words = vec![harness_name(model.harness)];
    words.extend(model.model.as_deref().map(model_word));
    words
}

/// "Claude, Opus", then its effort when one is chosen: "Claude, Opus, effort: high".
pub fn model_name(model: &RoleModel) -> String {
    let effort = model.effort.as_deref().map(|effort| {
        let word =
            effort_key(effort).map_or_else(|| effort.to_owned(), |key| tr(key).to_lowercase());
        trf("ui.roles.effort", &[("effort", word)])
    });
    let words: Vec<String> = parts(model).into_iter().chain(effort).collect();
    words.join(", ")
}

/// "Claude Opus": inside a list of other words.
pub fn short_name(model: &RoleModel) -> String {
    parts(model).join(" ")
}

/// "The Codex account has no credit left: the agent's own model is used for now."
pub fn fallback_words(fallback: &RoleFallback) -> String {
    let harness = harness_name(fallback.wanted.harness);
    trf(fallback.key(), &[("harness", harness)])
}

pub fn role_name(role: TeamRole) -> String {
    tr(match role {
        TeamRole::Chief => "ui.roles.chief",
        TeamRole::Developer => "ui.roles.developer",
        TeamRole::Reviewer => "ui.roles.reviewer",
        TeamRole::SmallJobs => "ui.roles.small_jobs",
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRow {
    pub role: TeamRole,
    pub name: String,
    /// "Reads the code, changes nothing."
    pub detail: String,
    /// "Like the agent", "Claude, Haiku".
    pub value: String,
    /// `None`: like the agent.
    pub choice: Option<RoleModel>,
    /// Those that can do the work of the role. The first one is shown while none is chosen.
    pub harnesses: Vec<HarnessKind>,
    /// "Recommended with Claude: Opus".
    pub recommended: Option<String>,
    /// The choice cannot work now, and what happens meanwhile.
    pub fallback: Option<String>,
    /// What a screen reader says of the field: "Model of the role Reviewer: Claude, Opus".
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolesPage {
    pub title: String,
    pub lead: String,
    /// Over the rows: "Models per role".
    pub heading: String,
    pub rows: Vec<RoleRow>,
    /// What "like the agent" means, and that a role gives no right.
    pub foot: String,
    /// "Saved".
    pub saved: String,
}

pub fn roles_page(view: &RolesView) -> RolesPage {
    RolesPage {
        title: tr("ui.roles.title"),
        lead: tr("ui.roles.lead"),
        heading: tr("ui.roles.heading"),
        rows: view.roles.iter().map(row).collect(),
        foot: tr("ui.roles.foot"),
        saved: tr("ui.catalog.saved"),
    }
}

/// The harnesses a role may run on, and the one of its choice in any case.
fn harnesses(role: &RoleView) -> Vec<HarnessKind> {
    let bare = |harness| RoleModel {
        harness,
        model: None,
        effort: None,
    };
    let mut offered = HARNESSES.to_vec();
    offered.retain(|harness| bare(*harness).suits(role.role));
    if let Some(own) = role.choice.as_ref().map(|choice| choice.harness)
        && !offered.contains(&own)
    {
        offered.push(own);
    }
    offered
}

fn row(role: &RoleView) -> RoleRow {
    let name = role_name(role.role);
    let value = match &role.choice {
        Some(choice) => model_name(choice),
        None => tr("ui.roles.as_agent"),
    };
    let recommended = role.recommended.as_ref().and_then(|model| {
        let args = [
            ("harness", harness_name(model.harness)),
            ("model", model_word(model.model.as_deref()?)),
        ];
        Some(trf("ui.roles.recommended", &args))
    });
    RoleRow {
        role: role.role,
        label: trf(
            "ui.roles.label",
            &[("role", name.clone()), ("model", value.clone())],
        ),
        detail: tr(match role.role {
            TeamRole::Chief => "ui.roles.chief.detail",
            TeamRole::Developer => "ui.roles.developer.detail",
            TeamRole::Reviewer => "ui.roles.reviewer.detail",
            TeamRole::SmallJobs => "ui.roles.small_jobs.detail",
        }),
        name,
        value,
        choice: role.choice.clone(),
        harnesses: harnesses(role),
        recommended,
        fallback: role.fallback.as_ref().map(fallback_words),
    }
}

mod queue;
pub use queue::{Picked, RoleQueue};

#[cfg(test)]
mod tests;
