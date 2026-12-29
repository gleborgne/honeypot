//! Asking for a review: the button, then its small window, with what it reads and costs.

use honeypot_client::board::BoardTask;
use honeypot_client::{ClientError, ReviewOffer, ReviewStart};
use honeypot_core::agent_review::{AgentReviewState, MAX_READERS, ReviewCost, ReviewScope};
use honeypot_core::roles::RoleModel;
use honeypot_core::{HarnessKind, RequestId};
use honeypot_i18n::{tr, trf, trn};

use super::standing::worker;
use super::{cost_words, current, is_fresh, shared_cost_words};
use crate::board::{full_stop, upper_first};
use crate::roles::{fallback_words, model_name};
use crate::style::AppIcon;

/// The code of the refusal the human can do something about.
const NO_REVIEWER: &str = "no_reviewer";

/// "Ask for a review", or "Start the review again" after one that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskButton {
    pub label: String,
    pub icon: AppIcon,
    /// The last one failed: no window, it starts again at once, on the same agent and scope.
    /// `None` too when that agent is no longer offered: the human chooses another.
    pub again: Option<AskForm>,
    /// Why it cannot be pressed: "No account can review now…".
    pub problem: Option<String>,
}

/// `None`: there is nothing to ask for. An agent works, no code changed, or this very work was
/// already reviewed.
pub fn ask_button(
    task: &BoardTask,
    offer: Option<&ReviewOffer>,
    gate: Option<&RequestId>,
) -> Option<AskButton> {
    let offer = offer.filter(|_| task.closed_at.is_none())?;
    let problem = match offer.refused.as_deref() {
        None => None,
        Some(NO_REVIEWER) => Some(refusal(NO_REVIEWER)),
        Some(_) => return None,
    };
    let review = current(task);
    let same_work = review.filter(|review| {
        is_fresh(review, gate)
            && offer
                .reviewed
                .as_ref()
                .is_none_or(|run| *run == review.reviewed)
    });
    let failed = match same_work.map(|review| (&review.state, review)) {
        Some((AgentReviewState::Running | AgentReviewState::Done, _)) => return None,
        Some((AgentReviewState::Failed { .. }, review)) => Some(review),
        Some((AgentReviewState::Stopped, _)) | None => None,
    };
    let offered = |model: &RoleModel| {
        // The human may have named a model no agent file has: its account is what counts.
        let harnesses = offer.models.iter().map(|choice| choice.model.harness);
        let usual = offer.who.reviewer.as_ref().map(|usual| usual.harness);
        harnesses.chain(usual).any(|one| one == model.harness)
    };
    let again = failed
        .filter(|review| review.agents().into_iter().all(offered))
        .map(|review| AskForm {
            readers: review.agents().into_iter().cloned().collect(),
            scope: review.scope,
            instructions: review.instructions.clone().unwrap_or_default(),
        });
    let (label, icon) = match failed {
        Some(_) => ("ui.agent_review.again", AppIcon::Relaunch),
        None => ("ui.agent_review.ask", AppIcon::AskReview),
    };
    Some(AskButton {
        label: tr(label),
        icon,
        again,
        problem,
    })
}

/// A sentence of its own.
pub(super) fn refusal(code: &str) -> String {
    let error = ClientError::Api {
        code: code.to_owned(),
        message: String::new(),
    };
    full_stop(&upper_first(&error.to_string()))
}

/// What the human chose in the window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AskForm {
    /// Those that read together. Empty: the model of the role.
    pub readers: Vec<RoleModel>,
    pub scope: ReviewScope,
    /// What to look at. May be empty.
    pub instructions: String,
}

impl AskForm {
    /// What the service is asked.
    pub fn start(&self) -> ReviewStart {
        let said = self.instructions.trim();
        ReviewStart {
            readers: self.readers.clone(),
            scope: self.scope,
            instructions: (!said.is_empty()).then(|| said.to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub model: RoleModel,
    /// "Claude, Opus".
    pub name: String,
    /// "recommended".
    pub note: Option<String>,
    pub chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeChoice {
    pub scope: ReviewScope,
    /// "The whole task".
    pub title: String,
    /// "12 files".
    pub detail: String,
    pub chosen: bool,
}

/// The window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub title: String,
    /// What the reviewer reads, does not see, and does not do.
    pub lead: String,
    /// "Agents that review", over the models.
    pub model_label: String,
    /// The chosen ones: at least one, unless nobody can review.
    pub readers: Vec<RoleModel>,
    /// What the agents already set run on, and the chosen ones.
    pub models: Vec<ModelChoice>,
    /// The programs whose account can review now.
    pub harnesses: Vec<HarnessKind>,
    /// The one "Add an agent" adds. `None`: there are as many as a review takes.
    pub next: Option<RoleModel>,
    pub add: String,
    /// "What they should look at", over the words of the human.
    pub instructions_label: String,
    pub instructions_hint: String,
    /// "What it reads".
    pub scope_label: String,
    /// One or two. With one there is nothing to choose.
    pub scopes: Vec<ScopeChoice>,
    /// What "Start" asks for: what the window shows as chosen. The last batch the human picked may
    /// be gone since.
    pub form: AskForm,
    /// "Your last 6 reviews: 40,000 to 90,000 tokens.", or "Cost: unknown".
    pub cost: String,
    /// The model of the role cannot work now, and why.
    pub fallback: Option<String>,
    pub problem: Option<String>,
    pub start: String,
    pub cancel: String,
    pub close: String,
}

pub fn ask(task: &BoardTask, offer: &ReviewOffer, form: &AskForm) -> Ask {
    let usual = offer.who.reviewer.as_ref();
    let readers: Vec<RoleModel> = match form.readers.is_empty() {
        true => usual.into_iter().cloned().collect(),
        false => form.readers.clone(),
    };
    let models = offer.models.iter().map(|choice| ModelChoice {
        name: model_name(&choice.model),
        note: (choice.recommended).then(|| tr("ui.agent_review.recommended")),
        chosen: readers.contains(&choice.model),
        model: choice.model.clone(),
    });
    let mut models: Vec<ModelChoice> = models.collect();
    // One the human wrote, or the model of the role, may be one no agent runs on.
    for model in readers.iter().rev() {
        if !models.iter().any(|m| m.model == *model) {
            let choice = ModelChoice {
                name: model_name(model),
                note: None,
                chosen: true,
                model: model.clone(),
            };
            models.insert(0, choice);
        }
    }
    let mut harnesses: Vec<HarnessKind> = Vec::new();
    for model in models.iter().map(|choice| choice.model.harness) {
        if !harnesses.contains(&model) {
            harnesses.push(model);
        }
    }
    let cost_of = |model: &RoleModel| {
        let known = offer.models.iter().find(|m| m.model == *model);
        match known {
            Some(model) => model.cost,
            None => offer.who.cost.filter(|_| usual == Some(model)),
        }
    };
    let alone = readers.len() < 2;
    let cost = match alone {
        true => cost_words(readers.first().and_then(cost_of).as_ref()),
        false => {
            let costs: Option<Vec<ReviewCost>> = readers.iter().map(cost_of).collect();
            shared_cost_words(costs.as_deref())
        }
    };
    let of_role = alone && readers.first() == usual;
    let fallback = offer.who.fallback.as_ref();
    let lead = match worker(task) {
        Some(who) if alone => trf("ui.agent_review.window.lead", &[("who", who)]),
        None if alone => tr("ui.agent_review.window.lead_nobody"),
        _ => tr("ui.agent_review.window.lead_several"),
    };
    let scopes = scopes(offer, form.scope);
    let scope = scopes.iter().find(|one| one.chosen).map(|one| one.scope);
    Ask {
        title: tr("ui.agent_review.ask"),
        form: AskForm {
            readers: form.readers.clone(),
            scope: scope.unwrap_or_default(),
            instructions: form.instructions.clone(),
        },
        lead,
        model_label: tr("ui.agent_review.window.agent"),
        next: (readers.len() < MAX_READERS)
            .then(|| next_reader(&readers, &models))
            .flatten(),
        problem: readers.is_empty().then(|| refusal(NO_REVIEWER)),
        readers,
        models,
        harnesses,
        add: tr("ui.agent_review.window.add"),
        instructions_label: tr("ui.agent_review.window.instructions"),
        instructions_hint: tr("ui.agent_review.window.instructions_hint"),
        scope_label: tr("ui.agent_review.window.scope"),
        scopes,
        cost,
        fallback: fallback.filter(|_| of_role).map(fallback_words),
        start: tr("ui.agent_review.window.start"),
        cancel: tr("ui.agent_review.window.cancel"),
        close: tr("ui.agent_review.window.close"),
    }
}

/// The one that brings the most: another program than those chosen, else another model.
fn next_reader(readers: &[RoleModel], models: &[ModelChoice]) -> Option<RoleModel> {
    let free = || {
        models
            .iter()
            .map(|m| &m.model)
            .filter(|m| !readers.contains(m))
    };
    let other = |m: &&RoleModel| !readers.iter().any(|r| r.harness == m.harness);
    let next = free().find(other).or_else(|| free().next()).cloned();
    // The same again: the human changes its model or its effort.
    next.or_else(|| readers.last().cloned())
}

fn scopes(offer: &ReviewOffer, chosen: ReviewScope) -> Vec<ScopeChoice> {
    let files = &offer.files;
    // As many files is not the same changes: the last batch may touch all of them again.
    let last = files.last_batch;
    let chosen = match last {
        Some(_) => chosen,
        None => ReviewScope::All,
    };
    let choice = |scope, title: &str, count: usize| ScopeChoice {
        scope,
        title: tr(title),
        detail: trn("ui.glance.files.count", count),
        chosen: scope == chosen,
    };
    let all = choice(ReviewScope::All, "ui.agent_review.scope.all", files.all);
    let last = last.map(|count| {
        choice(
            ReviewScope::LastBatch,
            "ui.agent_review.scope.last_batch",
            count,
        )
    });
    std::iter::once(all).chain(last).collect()
}
