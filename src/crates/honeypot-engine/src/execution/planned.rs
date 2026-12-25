//! A team started from a plan: HoneyPot creates its agents, asks the human when one of them
//! fails, and unites the work itself when nobody leads any more.

mod alone;
mod choices;
mod human;
mod notices;
mod seats;
mod versions;

use honeypot_core::StepId;
use honeypot_core::projection::AgentTrack;

use crate::tools::AgentId;

use super::ctx::ExecutionCtx;

pub(crate) use choices::{Led, asked_to_go_on, lead, play_seat, told};
pub(crate) use notices::tell_same_file;
pub(crate) use seats::{instructions, open_seats};
pub(crate) use versions::{Asker, integrate, keeps};

/// The team already did the step once, and the step runs again: the human sent the work back. One
/// agent corrects it, and creates others if it needs them.
pub(crate) fn is_over(ctx: &ExecutionCtx, step: &StepId, interrupted: bool) -> bool {
    let leaders = ctx.journal.with_state(|state| {
        let of_step = |a: &&AgentTrack| a.step == *step && a.parent.is_none();
        state.agents.values().filter(of_step).count()
    });
    leaders > usize::from(interrupted)
}

/// What the human calls an agent: its short name, else its id.
fn called(ctx: &ExecutionCtx, id: &AgentId) -> String {
    ctx.with_agent(id, |e| e.info.label.clone())
        .flatten()
        .unwrap_or_else(|| id.to_string())
}
