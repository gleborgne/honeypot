//! The one word that says where a point is, and the small words every screen of the points shares.

use honeypot_client::board::BoardTask;
use honeypot_client::description::referenced_files;
use honeypot_core::Actor;
use honeypot_core::projection::{
    PointRound, PointState, PointView, TaskPoint, before_points, points_given,
};
use honeypot_i18n::{tr, trf, trn};

use crate::board::agent_label;
use crate::style::AppIcon;
use crate::thread::excerpt;

/// "To review", "Available"… There is no other way to say where a point is.
pub fn state_word(state: PointState) -> String {
    tr(match state {
        PointState::ToCheck => "ui.points.state.to_check",
        PointState::ToResume => "ui.points.state.to_resume",
        PointState::Sent => "ui.points.state.sent",
        PointState::Doing => "ui.points.state.doing",
        PointState::Available => "ui.points.state.available",
        PointState::Good => "ui.points.state.good",
        PointState::Dropped => "ui.points.state.dropped",
    })
}

/// "For me": a point no agent sees.
pub fn private_word() -> String {
    tr("ui.points.state.private")
}

pub fn state_icon(state: PointState) -> AppIcon {
    match state {
        PointState::ToCheck => AppIcon::Asking,
        PointState::ToResume => AppIcon::Relaunch,
        PointState::Sent => AppIcon::Send,
        PointState::Doing => AppIcon::Doing,
        PointState::Available => AppIcon::CircleTodo,
        PointState::Good => AppIcon::Verified,
        PointState::Dropped => AppIcon::Kept,
    }
}

/// "Point 14".
pub fn point_name(number: u32) -> String {
    trn("ui.points.number", number)
}

/// The text of a point on one line; what it holds when it is only pictures.
pub fn title(text: &str) -> String {
    let words = excerpt(text);
    if !words.is_empty() {
        return words;
    }
    match pictures(text).len() {
        0 => tr("ui.points.wordless"),
        n => trn("ui.points.picture_only", n),
    }
}

/// What the human said in a message. One that gives points to an agent names them as the human
/// knows them, one per line, without what HoneyPot wrote for the agent.
pub(crate) fn human_words(text: &str) -> String {
    let (Some(before), Some(points)) = (before_points(text), points_given(text)) else {
        return text.trim().to_owned();
    };
    let points = points.iter();
    let points = points.map(|(number, words)| match title(words) {
        // Only pictures: the point has them.
        words if words == "…" => point_name(*number),
        words => said(point_name(*number), words),
    });
    let mut words: Vec<String> = points.collect();
    if !before.is_empty() {
        words.insert(0, format!("{before}\n"));
    }
    words.join("\n")
}

/// A picture of the task that a text shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its name in `attachments/`.
    pub file: String,
    /// "picture 1".
    pub label: String,
}

pub fn pictures(text: &str) -> Vec<Picture> {
    let files = referenced_files(text).into_iter().enumerate();
    files
        .map(|(n, file)| Picture {
            file,
            label: trn("ui.points.picture", n + 1),
        })
        .collect()
}

/// What an agent said with its last change: what the section of the request shows.
pub fn note(point: &TaskPoint) -> Option<&str> {
    let last = point.item.log.iter().rfind(|e| e.status.is_some())?;
    last.text.as_deref()
}

/// "%{head}: %{what}".
pub(super) fn said(head: String, what: String) -> String {
    trf("ui.points.said", &[("head", head), ("what", what)])
}

pub(crate) fn who(task: &BoardTask, actor: &Actor) -> String {
    match actor {
        Actor::Human => tr("ui.thread.you"),
        Actor::Concierge => tr("ui.thread.concierge"),
        Actor::Agent(agent) => agent_label(task, &agent.agent),
    }
}

/// The agent of a round: the one that works on it, else the one it was sent to.
pub(super) fn agent_of(task: &BoardTask, round: &PointRound) -> Option<String> {
    let worker = round.worker.as_ref().map(|w| w.agent.as_str());
    let id = worker.or(round.agent.as_deref())?;
    Some(agent_label(task, id))
}

/// The same, or "An agent".
pub(super) fn some_agent(task: &BoardTask, round: Option<&PointRound>) -> String {
    round
        .and_then(|round| agent_of(task, round))
        .unwrap_or_else(|| tr("ui.points.agent"))
}

/// The numbers the human knows, for the points of these ids: "13 and 15".
pub(crate) fn numbers(points: &[&PointView]) -> String {
    let numbers: Vec<String> = points.iter().map(|p| p.number.to_string()).collect();
    crate::thread::listed(&numbers)
}

/// A text with something to read in it.
pub(crate) fn worded(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// Why the point was dropped, in the words of who dropped it.
pub(super) fn drop_reason(point: &TaskPoint) -> Option<&str> {
    let dropped = honeypot_core::ItemStatus::Dropped;
    let last = (point.item.log.iter()).rfind(|entry| entry.status == Some(dropped))?;
    worded(last.text.as_deref())
}
