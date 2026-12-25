//! The agents of the plan, created by HoneyPot before the supervisor starts.

use std::sync::Arc;

use honeypot_config::resolve::ResolvedSupervisedStep;
use honeypot_core::{ExecutionEvent, StepId};

use crate::documents::ItemKey;
use crate::error::EngineError;
use crate::tools::{AgentId, ToolError};

use crate::execution::ctx::ExecutionCtx;
use crate::execution::team::{SpawnSpec, spawn};

/// What the supervisor of such a team is told.
pub(crate) fn instructions(max_agents: Option<u32>) -> String {
    let mut out = String::from(
        "## Supervision\n\nThe human split the plan between several agents. HoneyPot created them \
         for you, each one in its own copy of the code, with its items: they are listed below. Do \
         not do their work and do not create them again.\n\n\
         1. End your turn at once: you are woken up when they have all finished. Between them \
         they use `send_message`, and so may you.\n\
         2. Then merge the worktree of each one with `integrate_worktree`. When a file stops the \
         merge, unite the two versions yourself. When you cannot tell which one is right, call \
         `integrate_worktree` again with `ask_human: true`: the human chooses.\n\
         3. Check that the whole works, then call `complete_step`.\n\n\
         When one of them fails, the human decides what becomes of it. You are told only of what \
         is yours to do.\n",
    );
    if let Some(max) = max_agents {
        out.push_str(&format!("\nAt most {max} agent(s) at a time.\n"));
    }
    out
}

/// Creates the agents of the plan below `supervisor`, those that are not there yet, and lists
/// them all for it.
pub(crate) async fn open_seats(
    ctx: &Arc<ExecutionCtx>,
    supervisor: &AgentId,
    step: &ResolvedSupervisedStep,
    id: &StepId,
) -> Result<String, EngineError> {
    let mut out = String::from("\n\n## Your agents\n\n");
    for seat in &step.seats {
        let spec = seat
            .items
            .iter()
            .map(|item| item.parse())
            .collect::<Result<Vec<ItemKey>, ToolError>>()
            .map(|items| SpawnSpec {
                profile: seat.profile.clone(),
                prompt: seat.prompt.clone(),
                key: Some(seat.key.clone()),
                label: Some(seat.label.clone()),
                worktree: Some("new".to_owned()),
                items,
                runs_on: seat.runs_on.clone(),
                ..SpawnSpec::default()
            });
        let spawned = match spec {
            Ok(spec) => spawn(ctx, supervisor, spec).await,
            Err(e) => Err(e),
        };
        let items = seat.items.join("`, `");
        match spawned {
            Ok(spawned) => out.push_str(&format!(
                "- `{}` ({}): items `{items}`, worktree `{}`\n",
                spawned.agent,
                seat.label,
                spawned.worktree.unwrap_or_default()
            )),
            Err(e) => {
                ctx.append(ExecutionEvent::AgentError {
                    step: id.clone(),
                    agent: supervisor.to_string(),
                    message: format!("the agent {:?} was not created: {e}", seat.label),
                })?;
                out.push_str(&format!(
                    "- {}: NOT created ({e}). Create an agent for the items `{items}`, or do them \
                     yourself.\n",
                    seat.label
                ));
            }
        }
    }
    Ok(out)
}
