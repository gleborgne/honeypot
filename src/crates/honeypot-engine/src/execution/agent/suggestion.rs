//! What the human may answer to an agent that has finished, as its harness guesses it.
//!
//! The guess comes a few seconds after the end of the turn. The step does not wait for it: the
//! process stays a little longer beside the run, then stops.

use std::sync::Arc;
use std::time::Duration;

use honeypot_config::resolve::ResolvedStep;
use honeypot_core::{ExecutionEvent, ReplySuggested};
use honeypot_harness::HarnessSession;

use crate::execution::ctx::ExecutionCtx;

use super::AgentRun;

/// How long a process stays for it. A harness does not say when it has nothing to propose.
const WAIT: Duration = Duration::from_secs(12);

/// Whether the human answers this agent: the one in charge of the last step, or the one they
/// talk with once the run is over. The guess of the others would cost tokens for nobody.
pub(super) fn is_wanted(ctx: &ExecutionCtx, run: &AgentRun) -> bool {
    if ctx.resolved.read_only || ctx.parent_of(&run.id).is_some() {
        return false;
    }
    let last = ctx.resolved.root.steps.last();
    run.epilogue || matches!(last, Some(ResolvedStep::Agent(step)) if step.id == run.step.as_str())
}

/// Stops the session of an agent that has finished, once its suggestion is in the journal.
pub(super) fn wait_then_stop(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    mut session: Box<dyn HarnessSession>,
) {
    let (ctx, step, agent) = (Arc::clone(ctx), run.step.clone(), run.id.to_string());
    tokio::spawn(async move {
        let text = tokio::time::timeout(WAIT, session.reply_suggestion()).await;
        if let Ok(Some(text)) = text {
            let suggested = ReplySuggested {
                step,
                agent: agent.clone(),
                text,
            };
            if let Err(e) = ctx.append(ExecutionEvent::ReplySuggested(suggested)) {
                tracing::debug!(agent, error = %e, "keeping a suggested reply");
            }
        }
        if let Err(e) = session.stop().await {
            tracing::debug!(agent, error = %e, "stopping the session");
        }
    });
}
