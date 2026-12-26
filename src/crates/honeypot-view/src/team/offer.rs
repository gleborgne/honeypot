//! The team HoneyPot offers for a plan: "Start 3 agents?".

use std::collections::BTreeMap;

use honeypot_client::{PartModel, TeamAnswer};
use honeypot_core::HarnessKind;
use honeypot_core::models::HarnessModels;
use honeypot_core::roles::RoleFallback;
use honeypot_core::team_view::{ProposedPart, TeamProposal, TokenRange};
use honeypot_i18n::{tr, trf, trn};

use super::names::{names_list, runs_on, short_model};
use crate::thread::harness_title;
use crate::thread::session::thousands;

/// The models the human picked and did not send yet: id of the part -> model.
pub type Picks = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// "3 parts of the plan can move at the same time".
    pub title: String,
    /// "Start 3 agents? Each one works in its copy of the code…"
    pub question: String,
    pub parts: Vec<OfferPart>,
    /// "No planned file in common…"
    pub apart: String,
    /// The models chosen in the settings that cannot run now, and why. One line.
    pub fallback: Option<String>,
    /// What it will use, or that nobody knows.
    pub cost: String,
    /// "Start the 3 agents": the dark button.
    pub start: String,
    /// "Start a single agent". The question does not come back for this plan.
    pub alone: String,
}

/// One agent to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferPart {
    pub id: String,
    pub name: String,
    /// What it runs on, the choice of the human included: "Sonnet".
    pub model: String,
    /// The id of that model; `None`: the default one of the harness.
    pub model_id: Option<String>,
    /// Its models are the only ones to choose from. `None`: no choice.
    pub harness: Option<HarnessKind>,
    /// "Model of Écran": what the picker is called.
    pub model_label: String,
    /// Its work in the words of the plan; `None` when its name says it all.
    pub work: Option<String>,
    /// "Steps 2, 3 and 5. Planned files: …"
    pub detail: String,
}

pub fn offer(proposal: &TeamProposal, picks: &Picks) -> Offer {
    let count = proposal.parts.len();
    let united = match runs_on(&proposal.supervisor) {
        Some(model) => trf("ui.team.offer.united", &[("model", model)]),
        None => tr("ui.team.offer.united_plain"),
    };
    let parts = proposal.parts.iter();
    Offer {
        title: trn("ui.team.offer.title", count),
        question: format!("{} {united}", trn("ui.team.offer.ask", count)),
        parts: parts.map(|part| offer_part(part, picks)).collect(),
        apart: tr("ui.team.offer.apart"),
        fallback: fallback(&proposal.fallbacks),
        cost: cost(proposal.cost),
        start: trn("ui.team.offer.start", count),
        alone: tr("ui.team.offer.alone"),
    }
}

fn offer_part(proposed: &ProposedPart, picks: &Picks) -> OfferPart {
    let part = &proposed.part;
    let picked = picks.get(&part.id).cloned();
    let model_id = picked.or_else(|| proposed.agent.model.clone());
    let model = match &model_id {
        Some(id) => short_model(id),
        None => runs_on(&proposed.agent).unwrap_or_else(|| tr("ui.team.offer.any_model")),
    };
    let numbers: Vec<String> = part.items.iter().map(|i| i.number.to_string()).collect();
    let steps = match numbers.len() {
        1 => "ui.team.offer.steps.single",
        _ => "ui.team.offer.steps.several",
    };
    let mut detail = trf(steps, &[("numbers", names_list(&numbers))]);
    if !part.files.is_empty() {
        let files = [("files", part.files.join(", "))];
        detail = format!("{detail} {}", trf("ui.team.offer.files", &files));
    }
    let name = [("name", part.title.clone())];
    OfferPart {
        id: part.id.clone(),
        name: part.title.clone(),
        model_label: trf("ui.team.offer.model_of", &name),
        work: work(proposed),
        harness: proposed.agent.harness,
        model,
        model_id,
        detail,
    }
}

/// "List, search and card of a speaker": the titles of its items as one sentence.
fn work(proposed: &ProposedPart) -> Option<String> {
    let titles = proposed.part.items.iter().map(|item| item.title.trim());
    let titles: Vec<String> = titles
        .filter(|title| !title.is_empty())
        .enumerate()
        .map(|(ix, title)| match ix {
            0 => title.to_owned(),
            _ => lower_first(title),
        })
        .collect();
    let said = names_list(&titles);
    (!said.is_empty() && said != proposed.part.title.trim()).then_some(said)
}

/// "Search" after a comma is "search"; "API" stays as it is.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next();
    let rest = chars.as_str();
    match first {
        Some(c) if !rest.starts_with(char::is_uppercase) => {
            c.to_lowercase().chain(rest.chars()).collect()
        }
        _ => text.to_owned(),
    }
}

fn fallback(all: &[RoleFallback]) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    for one in all {
        let harness = harness_title(&one.wanted.harness.to_string());
        let line = trf(one.key(), &[("harness", harness)]);
        if !said.contains(&line) {
            said.push(line);
        }
    }
    (!said.is_empty()).then(|| said.join(" "))
}

fn cost(known: Option<TokenRange>) -> String {
    let start = match known {
        Some(range) => {
            let (low, high) = (thousands(range.low), thousands(range.high));
            trf("ui.team.offer.cost.known", &[("low", low), ("high", high)])
        }
        None => tr("ui.team.offer.cost.unknown"),
    };
    format!("{start} {}", tr("ui.team.offer.cost.more"))
}

/// A model of the menu of a part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub on: bool,
}

/// The models the harness of the part offers (`list`). The one it runs on is there even when the
/// list does not know it.
pub fn model_choices(part: &OfferPart, list: Option<&HarnessModels>) -> Vec<ModelChoice> {
    let current = part.model_id.as_deref();
    let models = list.into_iter().flat_map(|list| &list.models);
    let mut out: Vec<ModelChoice> = models
        .map(|model| ModelChoice {
            on: current.is_some_and(|id| id == model.id || Some(id) == model.full_id.as_deref()),
            id: model.id.clone(),
            name: short_model(&model.name),
        })
        .collect();
    if let Some(current) = current.filter(|_| !out.iter().any(|choice| choice.on)) {
        let missing = ModelChoice {
            id: current.to_owned(),
            name: part.model.clone(),
            on: true,
        };
        out.insert(0, missing);
    }
    out
}

/// What the two buttons send: `start` for the team. Only the models that changed go with it.
pub fn answer(proposal: &TeamProposal, picks: &Picks, start: bool) -> TeamAnswer {
    let parts = proposal.parts.iter().filter(|_| start);
    let changed = parts.filter_map(|part| {
        let model = picks.get(&part.part.id)?;
        (part.agent.model.as_ref() != Some(model)).then(|| PartModel {
            id: part.part.id.clone(),
            model: model.clone(),
        })
    });
    TeamAnswer {
        start,
        parts: changed.collect(),
        document: Some(proposal.document.clone()),
        version: Some(proposal.version),
        ..TeamAnswer::default()
    }
}
