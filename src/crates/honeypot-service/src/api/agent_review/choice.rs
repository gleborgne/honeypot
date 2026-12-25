//! Who reviews, and what it costs from the reviews already done.

use honeypot_config::model::Effort;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_config::review_run::{REVIEWER_AGENT, built_in_reviewer, put_on};
use honeypot_core::agent_review::ReviewCost;
use honeypot_core::roles::{FallbackReason, RoleFallback, RoleModel, TeamRole};
use honeypot_core::{HarnessKind, ProjectId};

use crate::api::roles::models;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Who reviews now.
pub struct Reviewer {
    pub agent: ResolvedAgent,
    pub runs_on: RoleModel,
    /// The human chose something else for the role, which cannot work now.
    pub fallback: Option<RoleFallback>,
}

/// Nothing can review now.
pub struct Refused {
    /// What would have reviewed.
    pub wanted: RoleModel,
    pub reason: FallbackReason,
}

impl From<Refused> for ApiError {
    fn from(refused: Refused) -> Self {
        if refused.reason == FallbackReason::ToolLimits {
            return ApiError::conflict(
                "reviewer_tools",
                format!(
                    "the tools of the reviewer are limited, and these limits do not exist in {}",
                    refused.wanted.harness
                ),
            )
            .with("harness", refused.wanted.harness.to_string());
        }
        ApiError::conflict(
            "no_reviewer",
            format!("no account can review now ({})", refused.wanted.harness),
        )
        .with("harness", refused.wanted.harness.to_string())
    }
}

/// The model of the request, once checked.
pub fn asked(core: &Core, model: &RoleModel) -> ApiResult<()> {
    let effort = model.effort.as_deref();
    let known = model.suits(TeamRole::Reviewer)
        && (model.model.as_deref()).is_none_or(honeypot_engine::is_model_name)
        && effort.is_none_or(|e| Effort::new(e).is_ok());
    if !known {
        return Err(ApiError::invalid(
            "invalid_role_model",
            "this model cannot review",
        ));
    }
    match core.unusable(model.harness) {
        None => Ok(()),
        Some(reason) => Err(Refused {
            wanted: model.clone(),
            reason,
        }
        .into()),
    }
}

/// Who reviews a work of `project` done with `worked_on`: what was `asked`, else the model of the
/// role, else the agent file, else HoneyPot's own reviewer on what did the work.
pub fn reviewer(
    core: &Core,
    project: &ProjectId,
    worked_on: Option<HarnessKind>,
    asked: Option<&RoleModel>,
) -> Result<Reviewer, Refused> {
    let file = from_file(core, project);
    let base = |harness: HarnessKind| file.clone().unwrap_or_else(|| built_in_reviewer(harness));
    let on = |choice: &RoleModel, fallback| {
        let mut agent = base(choice.harness);
        put_on(&mut agent, &choice.runs_on());
        let runs_on = runs_on(&agent);
        Reviewer {
            agent,
            runs_on,
            fallback,
        }
    };
    if let Some(asked) = asked {
        if loses_limits(file.as_ref(), asked.harness) {
            return Err(Refused {
                wanted: asked.clone(),
                reason: FallbackReason::ToolLimits,
            });
        }
        return Ok(on(asked, None));
    }
    let mut role = crate::roles::role_choice(core, TeamRole::Reviewer);
    if let Some(file) = &file {
        role = role.for_agent(TeamRole::Reviewer, file);
    }
    if let Some(choice) = &role.choice {
        return Ok(on(choice, None));
    }
    let own = file.as_ref().map(runs_on);
    let same = worked_on.map(only);
    let others = models(core).into_iter().map(|m| only(m.harness));
    let candidates = own.clone().into_iter().chain(same).chain(others);
    let candidates = candidates.filter(|c| !loses_limits(file.as_ref(), c.harness));
    let mut refused = None;
    for candidate in candidates.filter(|c| c.suits(TeamRole::Reviewer)) {
        let Some(reason) = core.unusable(candidate.harness) else {
            return Ok(match own.as_ref() == Some(&candidate) {
                true => Reviewer {
                    agent: base(candidate.harness),
                    runs_on: candidate,
                    fallback: role.fallback,
                },
                false => on(&candidate, role.fallback),
            });
        };
        refused.get_or_insert(Refused {
            wanted: candidate,
            reason,
        });
    }
    Err(refused.unwrap_or_else(|| Refused {
        wanted: only(HarnessKind::Claude),
        reason: FallbackReason::NoAccount,
    }))
}

/// The limits the agent file puts on the tools mean nothing on `harness`.
fn loses_limits(file: Option<&ResolvedAgent>, harness: HarnessKind) -> bool {
    file.is_some_and(|f| f.harness != harness && !f.tools.is_empty())
}

fn only(harness: HarnessKind) -> RoleModel {
    RoleModel {
        harness,
        model: None,
        effort: None,
    }
}

fn runs_on(agent: &ResolvedAgent) -> RoleModel {
    RoleModel {
        harness: agent.harness,
        model: agent.model.clone(),
        effort: agent.effort.as_ref().map(ToString::to_string),
    }
}

/// The reviewer of the root folder or of the project. One that cannot be read is left aside.
fn from_file(core: &Core, project: &ProjectId) -> Option<ResolvedAgent> {
    let catalog = core.catalog();
    honeypot_config::resolve::resolve_agent(&catalog, project.as_str(), REVIEWER_AGENT)
        .inspect_err(
            |e| tracing::warn!(%project, error = %e, "the reviewer of the files is left aside"),
        )
        .ok()
        .flatten()
}

/// What the agents already set can review with in `project`. A harness on its default model is
/// not repeated.
pub fn offered(core: &Core, project: Option<&ProjectId>) -> Vec<RoleModel> {
    let file = project.and_then(|project| from_file(core, project));
    let mut models = models(core);
    models.retain(|m| {
        m.suits(TeamRole::Reviewer)
            && core.unusable(m.harness).is_none()
            && !loses_limits(file.as_ref(), m.harness)
    });
    models
}

/// The range of the reviews done with this model on this machine.
pub fn cost(core: &Core, on: &RoleModel) -> Option<ReviewCost> {
    let board = core.board();
    let past = board.tasks.values().flat_map(|t| &t.agent_reviews);
    ReviewCost::of(
        past.filter(|r| r.harness == on.harness && r.model == on.model)
            .filter_map(|r| r.tokens)
            .map(|t| t.input_tokens.saturating_add(t.output_tokens)),
    )
}
