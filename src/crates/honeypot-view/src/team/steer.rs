//! What the human can do on a whole team, from the head of its task.

use honeypot_core::projection::{LaneState, WaitReason};
use honeypot_core::team_view::{TeamMember, TeamView};
use honeypot_core::{ExecutionId, ExecutionStatus};

use super::phone::is_at_work;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Steer {
    /// The actions of any run: this one asks for something else first.
    Usual,
    /// Stop everybody, and pause when they are not paused already.
    Team { run: ExecutionId, can_pause: bool },
}

/// `shown`, `status`: the run on screen. It can be an older one of the task while the team works in
/// another: the buttons are those of the team, and never act on what is only read.
pub fn steer(view: &TeamView, shown: &ExecutionId, status: ExecutionStatus) -> Steer {
    let run = view.execution.clone();
    if view.execution != *shown {
        return Steer::Team {
            run,
            can_pause: !is_paused(view),
        };
    }
    match status {
        ExecutionStatus::Running
        | ExecutionStatus::WaitingAnswer
        | ExecutionStatus::WaitingReview => Steer::Team {
            run,
            can_pause: true,
        },
        _ => Steer::Usual,
    }
}

/// Said by the agents: the status of a run that is not on screen is not known.
fn is_paused(view: &TeamView) -> bool {
    let waits = |member: &TeamMember| {
        let last = member.spans.last().map(|span| &span.state);
        matches!(
            last,
            Some(LaneState::Waiting {
                reason: WaitReason::Paused,
                ..
            })
        )
    };
    view.agents.iter().any(waits) && !view.agents.iter().any(is_at_work)
}
