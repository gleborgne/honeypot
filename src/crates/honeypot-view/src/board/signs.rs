//! The sign at the start of a card, and the icon of each fact under its sentence.

use honeypot_client::StallRule;
use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::KanbanColumn;
use honeypot_core::projection::Activity;

use super::{ChipKind, Group, Row, Say, SayKind};
use crate::style::AppIcon;

/// What stands before the title of a card: a dot, or an icon that names the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// Amber: nothing goes on without the human.
    Yours,
    Working,
    /// Its machine does not answer: an empty ring.
    Silent,
    /// The service does not answer: what the work does now is not known.
    Offline,
    Done,
    GivenUp,
    Circles,
    Stuck,
    Waits,
}

/// `alert`: the first one of the task. `cut`: the service does not answer.
pub fn sign(row: &Row, say: &Say, alert: Option<&Decision>, silent: bool, cut: bool) -> Sign {
    let finished = matches!(
        row.group,
        Group::DoneToday | Group::DoneEarlier | Group::Closed
    );
    if silent {
        return Sign::Silent;
    }
    if finished {
        return match row.task.column {
            KanbanColumn::Cancelled => Sign::GivenUp,
            _ => Sign::Done,
        };
    }
    // What waits for the human still does, whoever answers.
    if row.group == Group::YourTurn {
        return Sign::Yours;
    }
    if cut {
        return Sign::Offline;
    }
    match say.kind {
        SayKind::Alert => match alert.map(|alert| &alert.body) {
            Some(DecisionBody::StuckAlert {
                rule: StallRule::GoesInCircles,
                ..
            }) => Sign::Circles,
            _ => Sign::Stuck,
        },
        SayKind::Wait => Sign::Waits,
        _ if row.group == Group::Moving => Sign::Working,
        _ => Sign::Waits,
    }
}

/// `None` for the words that say something is absent.
pub fn chip_icon(kind: ChipKind, task: &BoardTask) -> Option<AppIcon> {
    let activity = task.glance.action.as_ref().map(|action| action.activity);
    Some(match kind {
        ChipKind::ToDecide => AppIcon::Asking,
        ChipKind::PointsToDo | ChipKind::PointsToCheck => AppIcon::Points,
        ChipKind::Action => match activity {
            Some(Activity::Exploring) => AppIcon::Reading,
            Some(Activity::Editing) => AppIcon::FileWrite,
            Some(Activity::Coordinating) => AppIcon::Agent,
            Some(Activity::Waiting) => AppIcon::Clock,
            Some(Activity::Checking | Activity::Unknown) | None => AppIcon::Command,
        },
        // "No file changed".
        ChipKind::Files if task.glance.files.as_ref().is_some_and(|f| f.count == 0) => return None,
        ChipKind::Files => AppIcon::FileWrite,
        ChipKind::AtWork => AppIcon::Agent,
        ChipKind::Tests => AppIcon::CircleCheck,
        ChipKind::Document => AppIcon::FileRead,
        ChipKind::Plan | ChipKind::NoPlan => return None,
    })
}
