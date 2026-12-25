//! Two agents write the same file: each one is told once, like a message of another agent.

use honeypot_core::{ExecutionEvent, SameFile, TeamEvent};

use crate::error::EngineError;
use crate::execution::ctx::ExecutionCtx;
use crate::execution::mail::NewMail;
use crate::sync::lock;
use crate::tools::AgentId;

use super::called;

/// Who signs what HoneyPot says.
const HONEYPOT: &str = "HoneyPot";

/// Tells the agents that write the same file and do not know it yet.
pub(crate) fn tell_same_file(ctx: &ExecutionCtx) -> Result<(), EngineError> {
    let untold = || ctx.journal.with_state(|state| state.untold_files());
    if untold().is_empty() {
        return Ok(());
    }
    // Two agents may write at the same moment: the second one finds nothing left to say.
    let _guard = lock(&ctx.spawn_lock);
    for file in untold() {
        ctx.append(ExecutionEvent::Team(TeamEvent::SameFile(file.clone())))?;
        for told in &file.told {
            let reader = AgentId::from(told.as_str());
            let live = ctx.with_agent(&reader, |e| e.info.status.is_live());
            if live != Some(true) {
                continue;
            }
            let mail = NewMail {
                text: text(ctx, &file, told),
                ..NewMail::default()
            };
            if let Err(e) = ctx.post(HONEYPOT, HONEYPOT, &reader, &mail) {
                tracing::warn!(agent = %reader, error = %e, "telling about a shared file");
            }
        }
    }
    Ok(())
}

fn text(ctx: &ExecutionCtx, file: &SameFile, reader: &str) -> String {
    let others: Vec<String> = file
        .agents
        .iter()
        .filter(|a| *a != reader)
        .map(|a| {
            let name = called(ctx, &AgentId::from(a.as_str()));
            match name == *a {
                true => name,
                false => format!("{name} ({a})"),
            }
        })
        .collect();
    let others = others.join(", ");
    let path = &file.path;
    if file.same_copy {
        format!(
            "`{path}` is also being changed by {others}, in the same folder as you: read it again \
             before each change, and agree with them on who changes what."
        )
    } else {
        format!(
            "`{path}` is also being changed by {others}, each in your own copy. Both versions will \
             be united at the end: keep your changes to it small, and agree with them if you \
             change the same lines. Nothing else is asked of you."
        )
    }
}
