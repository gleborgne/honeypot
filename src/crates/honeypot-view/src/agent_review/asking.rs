//! Asking for a review: the button, then its small window, with what it reads and costs.

use honeypot_client::board::BoardTask;
use honeypot_client::{ClientError, ReviewOffer};
use honeypot_core::RequestId;
use honeypot_core::agent_review::{AgentReviewState, ReviewScope};
use honeypot_core::roles::RoleModel;
use honeypot_i18n::{tr, trf, trn};

use super::standing::worker;
use super::{cost_words, current, is_fresh};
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
        offer.models.iter().any(|choice| choice.model == *model)
            || offer.who.reviewer.as_ref() == Some(model)
    };
    let again = failed
        .filter(|review| offered(&review.agent))
        .map(|review| AskForm {
            model: Some(review.agent.clone()),
            scope: review.scope,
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
    /// `None`: the model of the role.
    pub model: Option<RoleModel>,
    pub scope: ReviewScope,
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
    /// "Agent", over the models.
    pub model_label: String,
    /// The name of the chosen one.
    pub model: String,
    pub models: Vec<ModelChoice>,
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
    let chosen = form.model.as_ref().or(usual);
    let models = offer.models.iter().map(|choice| ModelChoice {
        name: model_name(&choice.model),
        note: (choice.recommended).then(|| tr("ui.agent_review.recommended")),
        chosen: Some(&choice.model) == chosen,
        model: choice.model.clone(),
    });
    let mut models: Vec<ModelChoice> = models.collect();
    // The model of the role may be one no agent runs on.
    if let Some(model) = chosen.filter(|_| !models.iter().any(|m| m.chosen)) {
        let choice = ModelChoice {
            name: model_name(model),
            note: None,
            chosen: true,
            model: model.clone(),
        };
        models.insert(0, choice);
    }
    let known = offer.models.iter().find(|m| Some(&m.model) == chosen);
    let cost = match known {
        Some(model) => model.cost,
        None => offer.who.cost.filter(|_| chosen == usual),
    };
    let fallback = offer.who.fallback.as_ref();
    let lead = match worker(task) {
        Some(who) => trf("ui.agent_review.window.lead", &[("who", who)]),
        None => tr("ui.agent_review.window.lead_nobody"),
    };
    let scopes = scopes(offer, form.scope);
    let scope = scopes.iter().find(|one| one.chosen).map(|one| one.scope);
    Ask {
        title: tr("ui.agent_review.ask"),
        form: AskForm {
            model: form.model.clone(),
            scope: scope.unwrap_or_default(),
        },
        lead,
        model_label: tr("ui.agent_review.window.agent"),
        model: chosen.map(model_name).unwrap_or_default(),
        models,
        scope_label: tr("ui.agent_review.window.scope"),
        scopes,
        cost: cost_words(cost.as_ref()),
        fallback: fallback.filter(|_| chosen == usual).map(fallback_words),
        problem: chosen.is_none().then(|| refusal(NO_REVIEWER)),
        start: tr("ui.agent_review.window.start"),
        cancel: tr("ui.agent_review.window.cancel"),
        close: tr("ui.agent_review.window.close"),
    }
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
