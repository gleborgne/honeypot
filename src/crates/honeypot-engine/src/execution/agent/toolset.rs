//! The tools a session is shown. Those of no use to it are left out of its catalogue, for the
//! whole session. This gives and takes no right: every call is still checked.

use honeypot_config::resolve::ResolvedAgent;
use honeypot_harness::OwnMeans;

use crate::execution::ctx::ExecutionCtx;
use crate::tools::{Role, hidden_from_readers};

use super::AgentRun;

/// What an agent can do, for the choice of its tools.
#[derive(Debug, Clone, Copy, Default)]
struct Situation {
    /// What its harness does by itself.
    own: OwnMeans,
    may_create_agents: bool,
    /// It may start runs, followed like the agents it creates.
    supervises: bool,
    /// It created agents, which it can follow whatever it may create now.
    has_agents: bool,
    /// Same for the worktrees it asked for.
    has_worktrees: bool,
    /// A repository it works in declares a check.
    has_checks: bool,
    /// Another agent created it, and reads what it hands back.
    created: bool,
}

/// The tools to leave out, except those that `texts` name: nobody is told to use a tool it does
/// not see.
fn hidden(situation: Situation, texts: &[&str]) -> Vec<String> {
    let Situation {
        own,
        may_create_agents,
        supervises,
        has_agents,
        has_worktrees,
        has_checks,
        created,
    } = situation;
    let follows = may_create_agents || supervises || has_agents;
    [
        ("request_permission", !own.permissions),
        ("run_check", has_checks),
        ("spawn_agent", may_create_agents),
        ("create_worktree", may_create_agents),
        ("integrate_worktree", may_create_agents || has_worktrees),
        ("wait_agent", follows),
        ("read_result", follows),
        ("stop_agent", follows),
        ("submit_result", created),
    ]
    .into_iter()
    .filter(|(tool, useful)| !useful && !texts.iter().any(|text| text.contains(tool)))
    .map(|(tool, _)| tool.to_owned())
    .collect()
}

/// The tools the next session of `run` is not shown.
pub(super) fn hidden_tools(ctx: &ExecutionCtx, run: &AgentRun) -> Vec<String> {
    if ctx.resolved.read_only {
        return hidden_from_readers();
    }
    let (may_create_agents, supervises, has_checks) = ctx
        .with_agent(&run.id, |e| {
            (
                e.crew.open_at(e.depth).is_some(),
                e.info.role == Role::Supervisor,
                e.place
                    .workspace
                    .repos()
                    .iter()
                    .any(|r| !r.checks.is_empty()),
            )
        })
        .unwrap_or((true, true, true));
    let situation = Situation {
        own: own_means(ctx, &run.agent),
        may_create_agents,
        supervises,
        has_agents: !ctx.descendants(&run.id).is_empty(),
        has_worktrees: ctx.has_worktrees(&run.id),
        has_checks,
        created: run.role == Role::SubAgent,
    };
    let instructions = run.agent.instructions.as_deref().unwrap_or_default();
    let mut hidden = hidden(situation, &[&run.prompt, instructions]);
    // Only a review by an agent gives remarks.
    hidden.push("submit_verdict.remarks".to_owned());
    hidden
}

fn own_means(ctx: &ExecutionCtx, agent: &ResolvedAgent) -> OwnMeans {
    ctx.services.harnesses.own_means(agent)
}

/// Whether every harness that may run this agent, its fallbacks included, gives its to-do list.
pub(super) fn shows_its_plan(ctx: &ExecutionCtx, agent: &ResolvedAgent) -> bool {
    let mut next = Some(agent);
    while let Some(agent) = next {
        if !own_means(ctx, agent).plan {
            return false;
        }
        next = agent.fallback.as_deref();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAD: Situation = Situation {
        own: OwnMeans {
            plan: false,
            permissions: false,
        },
        may_create_agents: true,
        supervises: false,
        has_agents: false,
        has_worktrees: false,
        has_checks: true,
        created: true,
    };

    #[test]
    fn an_agent_that_can_do_everything_sees_everything() {
        assert!(hidden(LEAD, &[]).is_empty());
    }

    #[test]
    fn an_agent_too_deep_keeps_what_follows_its_own_agents() {
        let deep = Situation {
            may_create_agents: false,
            ..LEAD
        };
        assert_eq!(
            hidden(deep, &[]),
            [
                "spawn_agent",
                "create_worktree",
                "integrate_worktree",
                "wait_agent",
                "read_result",
                "stop_agent"
            ]
        );
        let owner = Situation {
            has_agents: true,
            has_worktrees: true,
            ..deep
        };
        assert_eq!(hidden(owner, &[]), ["spawn_agent", "create_worktree"]);
    }

    #[test]
    fn a_supervisor_without_agents_follows_the_runs_it_starts() {
        let alone = Situation {
            may_create_agents: false,
            supervises: true,
            ..LEAD
        };
        assert_eq!(
            hidden(alone, &[]),
            ["spawn_agent", "create_worktree", "integrate_worktree"]
        );
    }

    #[test]
    fn a_tool_named_in_what_it_is_told_stays() {
        let native = Situation {
            own: OwnMeans {
                plan: true,
                permissions: true,
            },
            has_checks: false,
            ..LEAD
        };
        assert_eq!(hidden(native, &[]), ["request_permission", "run_check"]);
        let told = ["Do the work.", "Call `run_check` at the end."];
        assert_eq!(hidden(native, &told), ["request_permission"]);
    }
}
