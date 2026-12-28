//! What a team runs: the recipe of one agent followed by a review, where a supervisor leads one
//! agent for each part of the plan.

use honeypot_config::ResolvedOrchestration;
use honeypot_config::model::{PermissionMode, PermissionRule};
use honeypot_config::resolve::{ResolvedAgent, ResolvedSeat, ResolvedStep, ResolvedSupervisedStep};
use honeypot_config::review_run::put_on;
use honeypot_core::RunsOn;
use honeypot_core::roles::{RoleFallback, TeamRole};
use honeypot_core::team_plan::TeamPart;
use honeypot_core::team_view::TeamAgent;

use crate::core::Core;
use crate::roles::role_choice;

/// What the agents of a team run on: the choice of the human for their role, else what their
/// profile says.
#[derive(Clone)]
pub(super) struct Models {
    pub supervisor: RunsOn,
    pub part: RunsOn,
    /// The choices left aside, and why.
    pub fallbacks: Vec<RoleFallback>,
}

impl Models {
    pub fn of(core: &Core, agent: &ResolvedAgent) -> Self {
        let mut fallbacks = Vec::new();
        let mut on = |role| {
            let role = role_choice(core, role).for_agent(role, agent);
            fallbacks.extend(role.fallback);
            let mut agent = agent.clone();
            if let Some(choice) = &role.choice {
                put_on(&mut agent, &choice.runs_on());
            }
            runs_on(&agent)
        };
        Self {
            supervisor: on(TeamRole::Chief),
            part: on(TeamRole::Developer),
            fallbacks,
        }
    }
}

fn runs_on(agent: &ResolvedAgent) -> RunsOn {
    RunsOn {
        harness: Some(agent.harness),
        model: agent.model.clone(),
        effort: agent.effort.as_ref().map(ToString::to_string),
    }
}

pub(super) fn team_agent(agent: &ResolvedAgent, runs_on: &RunsOn) -> TeamAgent {
    TeamAgent {
        profile: agent.name.clone(),
        harness: runs_on.harness.or(Some(agent.harness)),
        model: runs_on.model.clone(),
    }
}

/// Every agent a frozen configuration names.
pub(super) fn agents_of(config: &serde_json::Value) -> Vec<ResolvedAgent> {
    fn walk(steps: Vec<ResolvedStep>, out: &mut Vec<ResolvedAgent>) {
        for step in steps {
            match step {
                ResolvedStep::Agent(s) => out.push(s.agent),
                ResolvedStep::Supervised(s) => {
                    out.push(s.supervisor);
                    out.extend(s.allowed_agents);
                }
                ResolvedStep::Loop(s) => walk(s.steps, out),
                ResolvedStep::Orchestration(s) => walk(s.scope.steps, out),
                ResolvedStep::HumanGate(_) | ResolvedStep::Action(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Ok(resolved) = <ResolvedOrchestration as serde::Deserialize>::deserialize(config) {
        walk(resolved.root.steps, &mut out);
        out.extend(resolved.agents);
    }
    out
}

/// This agent may change files.
pub(super) fn can_write(agent: &ResolvedAgent) -> bool {
    let denied = PermissionRule::Mode(PermissionMode::Deny);
    let writes = |tool: &String| ["Edit", "Write"].contains(&&**tool);
    let tools = &agent.tools;
    agent.permissions.edit_files != Some(denied)
        && tools.allow.as_ref().is_none_or(|t| t.iter().any(writes))
        && !tools.deny.as_ref().is_some_and(|t| t.iter().any(writes))
}

/// The plan the agents carry out.
pub(super) struct Plan<'a> {
    pub document: &'a str,
    pub title: &'a str,
}

/// Turns the recipe `agent:<name>` into a team: its agent leads, and does nothing of the plan.
/// `leads`: what the supervisor runs on. `picks`: what each part runs on, in the same order.
/// `false`: it is no such recipe.
pub(super) fn into_team(
    resolved: &mut ResolvedOrchestration,
    plan: &Plan<'_>,
    parts: &[TeamPart],
    leads: &RunsOn,
    picks: Vec<RunsOn>,
) -> bool {
    let Some(ResolvedStep::Agent(step)) = resolved.root.steps.first().cloned() else {
        return false;
    };
    let mut supervisor = step.agent.clone();
    if leads.harness.is_some_and(|h| h != supervisor.harness) {
        // It is made for the first harness.
        supervisor.fallback = None;
    }
    put_on(&mut supervisor, leads);
    let seats = parts.iter().zip(picks).map(|(part, runs_on)| ResolvedSeat {
        key: format!("part-{}", part.id),
        label: part.title.clone(),
        profile: step.agent.name.clone(),
        prompt: prompt(plan, part, parts),
        items: (part.items.iter())
            .map(|item| format!("{}#{}", plan.document, item.id))
            .collect(),
        runs_on,
    });
    resolved.root.steps[0] = ResolvedStep::Supervised(ResolvedSupervisedStep {
        seats: seats.collect(),
        id: step.id,
        supervisor,
        allowed_agents: vec![step.agent],
        max_agents: None,
        input: step.input,
        output: step.output,
        on_error: step.on_error,
    });
    resolved.hash = resolved.compute_hash();
    true
}

fn prompt(plan: &Plan<'_>, part: &TeamPart, all: &[TeamPart]) -> String {
    let document = plan.document;
    let mut out = format!(
        "You do one part of the plan `{document}` (\"{}\"), in your own copy of the code. Read \
         the whole plan first with `read_document`.\n\nYour items, in this order:\n",
        plan.title
    );
    for item in &part.items {
        out.push_str(&format!(
            "- {}. {} (`{document}#{}`)\n",
            item.number, item.title, item.id
        ));
    }
    out.push_str(&format!(
        "\nThe plan expects you to change: {}. Change another file only when your items need \
         it.\n\nOther agents do the rest at the same time, each in its own copy. Do not do \
         their work:\n",
        names(&part.files)
    ));
    for other in all.iter().filter(|other| other.id != part.id) {
        out.push_str(&format!("- {}: {}\n", other.title, names(&other.files)));
    }
    out.push_str(
        "\nSay where each of your items stands with `update_item`. When you need something from \
         another agent, ask it with `send_message`. End with `submit_result`: what is done, what \
         is left, what could go wrong.",
    );
    out
}

fn names(files: &[String]) -> String {
    let named: Vec<String> = files.iter().map(|f| format!("`{f}`")).collect();
    named.join(", ")
}

/// What a single agent that carries out the plan is told, after the description of the task.
pub(super) fn single(plan: &Plan<'_>) -> String {
    format!(
        "\n\nCarry out the plan `{}` (\"{}\"): read it with `read_document`, do its items that \
         remain, and say where each one stands with `update_item`.",
        plan.document, plan.title
    )
}
