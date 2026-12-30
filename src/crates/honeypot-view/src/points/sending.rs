//! Giving points to an agent: the band under the list, the four ways to give them, and those
//! that leave by themselves with a launch or a review.

use std::collections::HashSet;

use honeypot_client::board::BoardTask;
use honeypot_client::points::{PointsRoute, When};
use honeypot_core::projection::{PointView, WaitReason};
use honeypot_core::{AgentRef, ExecutionStatus, PointPromise};
use honeypot_i18n::{tr, trf, trn};

use super::gestures::{Done, UndoWords, Undoing};
use super::words::numbers;
use crate::board::{agent_name, full_stop};
use crate::style::AppIcon;
use crate::viewmodel::can_start;

/// The points the human may give to an agent.
pub fn ready(task: &BoardTask) -> impl Iterator<Item = &PointView> {
    task.points.iter().filter(|p| p.state.can_leave())
}

/// How many of them there are.
pub fn pending(task: &BoardTask) -> usize {
    ready(task).count()
}

/// An agent asked for a review and waits for the answer.
pub fn review(task: &BoardTask) -> bool {
    matches!(task.status, Some(ExecutionStatus::WaitingReview))
}

/// The points that leave with a launch (`NextBatch`) or with an answer to a review: the ticked
/// ones, and those promised for that moment, that the service adds whatever is ticked. Those
/// promised for the other moment stay.
pub fn selected(task: &BoardTask, excluded: &HashSet<u64>, when: PointPromise) -> Vec<u64> {
    let leaves = |p: &&PointView| match p.promised {
        Some(promised) => promised == when,
        None => !excluded.contains(&p.id),
    };
    ready(task).filter(leaves).map(|p| p.id).collect()
}

/// Where points go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// `send_points`, to this agent.
    Agent(AgentRef),
    /// Nobody works: the panel of the launch, with these points ticked.
    Launch,
    /// `promise_points`.
    Promise(PointPromise),
    /// The form of `to_task.rs`, then `points_to_task`.
    NewTask,
}

/// One line of "Give in another way".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub way: Way,
    pub icon: AppIcon,
    pub label: String,
    pub detail: String,
}

/// The band under the list, once a point is ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Band {
    /// The ticked points that can still leave, in the order of the list: what to send.
    pub ids: Vec<u64>,
    /// "2 points ticked".
    pub count: String,
    /// "13 and 15. Dev gets them when its current action ends."
    pub detail: String,
    /// The same where nothing says these are points: "Points 13 and 15. Dev gets them…"
    pub full_detail: String,
    /// "Untick".
    pub uncheck: String,
    /// "Send to Dev", "Launch with 2 points", "With my review".
    pub button: String,
    /// The same with the number: "Send 2 points to Dev".
    pub full_button: String,
    pub icon: AppIcon,
    /// What the button does.
    pub way: Way,
    /// "Give in another way", the tooltip of the chevron.
    pub other: String,
    /// The ways, the one of the button first. No launch while a review waits, nor
    /// when a run was stopped half-way.
    pub choices: Vec<Choice>,
}

/// `None` when nothing is ticked, or when what is ticked cannot leave any more.
/// `route`: who would get the points now, `None` when nobody works.
pub fn band(task: &BoardTask, checked: &HashSet<u64>, route: Option<&PointsRoute>) -> Option<Band> {
    let points: Vec<_> = ready(task).filter(|p| checked.contains(&p.id)).collect();
    if points.is_empty() {
        return None;
    }
    let count = points.len();
    // The answer to the review is what starts the agent again.
    let answers = route.is_none() && review(task);
    // A run that was stopped is resumed, not doubled: nothing to launch.
    let held = route.is_none() && !answers && !can_start(task.status);
    let what = match (answers, held) {
        (true, _) => full_stop(&trn("ui.points.choice.review.detail", count)),
        (_, true) => full_stop(&trn("ui.points.choice.next.detail", count)),
        _ => gets(task, count, route),
    };
    let detail = |key: &str| {
        let args = [
            ("n", count.to_string()),
            ("list", numbers(&points)),
            ("what", what.clone()),
        ];
        trf(key, &args)
    };
    let alone = || match (answers, held) {
        (true, _) => tr("ui.points.choice.review"),
        (_, true) => tr("ui.points.choice.next"),
        _ => trn("ui.points.send.launch", count),
    };
    let mut choices = choices(count, &what, route);
    if answers || held {
        choices.remove(0);
    }
    if answers {
        choices.swap(0, 1);
    }
    let who = route.map(reader);
    Some(Band {
        ids: points.iter().map(|p| p.id).collect(),
        count: trn("ui.points.band.count", count),
        detail: detail("ui.points.band.numbers"),
        full_detail: detail("ui.points.band.points"),
        uncheck: tr("ui.points.band.uncheck"),
        button: match &who {
            Some(who) => trf("ui.points.send.to", &[("who", who.clone())]),
            None => alone(),
        },
        full_button: match who {
            Some(who) => {
                let args = [("n", count.to_string()), ("who", who)];
                trf("ui.points.send.count", &args)
            }
            None => alone(),
        },
        icon: choices[0].icon,
        way: choices[0].way.clone(),
        other: tr("ui.points.band.other"),
        choices,
    })
}

/// "Send to Dev": the button of a point that leaves as soon as it is written.
pub fn send_to(route: &PointsRoute) -> String {
    trf("ui.points.send.to", &[("who", reader(route))])
}

/// "Dev". An agent without a label of its own comes under the name of its file: "dev", "dev-1".
fn reader(route: &PointsRoute) -> String {
    let label = route.to.label.trim();
    let written = label.contains(' ') || label.starts_with(char::is_uppercase);
    agent_name(written.then_some(label), &route.to.agent.agent)
}

fn now_way(route: Option<&PointsRoute>) -> Way {
    match route {
        Some(route) => Way::Agent(route.to.agent.clone()),
        None => Way::Launch,
    }
}

fn now_icon(route: Option<&PointsRoute>) -> AppIcon {
    match route {
        Some(_) => AppIcon::Send,
        None => AppIcon::Play,
    }
}

/// "Dev gets them when its current action ends."
fn gets(task: &BoardTask, count: usize, route: Option<&PointsRoute>) -> String {
    let Some(route) = route else {
        return trn("ui.points.gets.launch", count);
    };
    let to = &route.to.agent;
    let mut agents = task.glance.agents.iter();
    let known = agents.find(|a| a.id == to.agent && a.execution == to.execution);
    // It has no action to end: it waits for a message.
    let idle = known.is_some_and(|agent| agent.wait == Some(WaitReason::Message));
    let key = match route.when {
        When::EndOfTurn => "ui.points.gets.turn",
        When::Now if idle => "ui.points.gets.at_once",
        When::Now => "ui.points.gets.action",
    };
    let who = reader(route);
    trf(key, &[("n", count.to_string()), ("who", who)])
}

/// The button that sends a point as it is written, and what happens then: "Send to Dev", "Dev
/// gets it when its current action ends."
pub fn send_note(task: &BoardTask, route: &PointsRoute) -> (String, String) {
    let label = trf("ui.points.send.to", &[("who", reader(route))]);
    (label, gets(task, 1, Some(route)))
}

fn choices(count: usize, gets: &str, route: Option<&PointsRoute>) -> Vec<Choice> {
    let now = tr(match route {
        Some(_) => "ui.points.choice.now",
        None => "ui.points.choice.launch",
    });
    vec![
        Choice {
            way: now_way(route),
            icon: now_icon(route),
            label: now,
            detail: gets.trim_end_matches('.').to_owned(),
        },
        Choice {
            way: Way::Promise(PointPromise::NextBatch),
            icon: AppIcon::NextBatch,
            label: tr("ui.points.choice.next"),
            detail: trn("ui.points.choice.next.detail", count),
        },
        Choice {
            way: Way::Promise(PointPromise::Review),
            icon: AppIcon::InReview,
            label: tr("ui.points.choice.review"),
            detail: trn("ui.points.choice.review.detail", count),
        },
        Choice {
            way: Way::NewTask,
            icon: AppIcon::External,
            label: tr("ui.points.choice.task"),
            detail: tr("ui.points.choice.task.detail"),
        },
    ]
}

/// What to say once `send_points` answered. "Undo" only while it has not read them: an agent
/// that gets them in the middle of its turn may read them at any moment.
pub fn sent(ids: &[u64], route: &PointsRoute) -> Done {
    let n = ids.len();
    let args = [("n", n.to_string()), ("who", reader(route))];
    let undo = (route.when == When::EndOfTurn).then(|| {
        let undone = trn("ui.points.sent.undone", n);
        UndoWords::new(Undoing::TakeBack(ids.to_vec()), undone)
    });
    Done {
        text: trf("ui.points.sent", &args),
        undo,
    }
}

/// What to say once `promise_points` answered. `before`: the task as it was, for "Undo".
pub fn promised(before: Option<&BoardTask>, ids: &[u64], when: PointPromise) -> Done {
    let n = ids.len();
    let key = match when {
        PointPromise::NextBatch => "ui.points.promised.next",
        PointPromise::Review => "ui.points.promised.review",
    };
    let was = |id: u64| {
        let point = before?.points.iter().find(|p| p.is(id))?;
        point.promised
    };
    let mut back: Vec<(Vec<u64>, Option<PointPromise>)> = Vec::new();
    for &id in ids {
        match back.iter_mut().find(|(_, to)| *to == was(id)) {
            Some((same, _)) => same.push(id),
            None => back.push((vec![id], was(id))),
        }
    }
    let undone = match back.iter().all(|(_, to)| to.is_none()) {
        true => trn("ui.points.undone.unpromise", n),
        false => trn("ui.points.undone.promise_back", n),
    };
    Done {
        text: trn(key, n),
        undo: Some(UndoWords::new(Undoing::Promise(back), undone)),
    }
}

/// The points that leave by themselves, on the panel of the launch or of the review. They have
/// no box there: the way to keep one is "Cancel" on its row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlsoLeaving {
    /// "Also leaving".
    pub title: String,
    /// "Points 15 and 17, kept for your review".
    pub text: String,
    pub ids: Vec<u64>,
}

/// `None` when nothing was promised for this moment.
pub fn also_leaving(task: &BoardTask, when: PointPromise) -> Option<AlsoLeaving> {
    let points: Vec<_> = ready(task).filter(|p| p.promised == Some(when)).collect();
    let key = match when {
        PointPromise::NextBatch => "ui.points.also.next",
        PointPromise::Review => "ui.points.also.review",
    };
    let args = [("n", points.len().to_string()), ("list", numbers(&points))];
    (!points.is_empty()).then(|| AlsoLeaving {
        title: tr("ui.points.also"),
        text: trf(key, &args),
        ids: points.iter().map(|p| p.id).collect(),
    })
}
