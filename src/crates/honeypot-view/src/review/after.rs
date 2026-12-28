//! What is said once a decision is in. `review` is the one the human answered, before anything is
//! read again.

use honeypot_client::Decided;
use honeypot_core::{OpenChoice, TaskId};
use honeypot_i18n::{tr, trf, trn};

use super::Review;
use super::corrections::{LeavingKind, corrections_panel};
use super::open_points::agent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct After {
    pub text: String,
    /// The follow-up task, with the words of its link: "Open the follow-up task".
    pub opens: Option<(String, TaskId)>,
    /// The work is not approved: the task goes on.
    pub goes_on: bool,
}

/// After `approve_review`, or `approve_task` with its `decided`.
pub fn after_approval(review: &Review<'_>, decided: &Decided) -> After {
    let open = review.open_points();
    let points = |key: &str| {
        let numbers = ("numbers", review.listed(&open));
        trf(key, &[("n", open.len().to_string()), numbers])
    };
    if decided.goes_on() {
        let count = ("n", open.len().to_string());
        let numbers = ("numbers", review.listed(&open));
        let text = match agent(review, &open) {
            Some(who) => trf("ui.guided.after.back", &[count, numbers, ("who", who)]),
            None => trf("ui.guided.after.back.any", &[count, numbers]),
        };
        return After {
            text,
            opens: None,
            goes_on: true,
        };
    }
    let approved = match decided.accepted {
        0 => tr("ui.guided.after.approved"),
        n => trn("ui.guided.after.approved_unseen", n),
    };
    let then = match (decided.open, &decided.follow_up) {
        (Some(OpenChoice::NewTask), Some(_)) => Some(points("ui.guided.after.new_task")),
        // The approval holds: the service makes the task with its next command.
        (Some(OpenChoice::NewTask), None) => Some(points("ui.guided.after.new_task_later")),
        (Some(OpenChoice::Accept), _) => Some(points("ui.guided.after.left_out")),
        (Some(OpenChoice::MarkDone), _) => Some(points("ui.guided.after.marked_done")),
        _ => None,
    };
    let follow_up = decided.follow_up.clone();
    After {
        text: match then {
            Some(then) => format!("{approved} {then}"),
            None => approved,
        },
        opens: follow_up.map(|task| (tr("ui.guided.after.open"), task)),
        goes_on: false,
    }
}

/// After `ask_corrections`.
pub fn after_corrections(review: &Review<'_>) -> After {
    let leaving = corrections_panel(review).leaving;
    let points = leaving.iter().filter(|l| l.kind != LeavingKind::Comments);
    let points: usize = points.map(|line| line.ids.len()).sum();
    After {
        text: match points {
            0 => tr("ui.guided.after.corrections"),
            n => trn("ui.guided.after.corrections_points", n),
        },
        opens: None,
        goes_on: true,
    }
}
