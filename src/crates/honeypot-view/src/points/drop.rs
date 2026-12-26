//! Dropping a point: why, when the human wants to say it.

use honeypot_core::projection::PointState;
use honeypot_core::projection::PointView;
use honeypot_i18n::{tr, trf};

use super::words::some_agent;
use honeypot_client::board::BoardTask;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropForm {
    /// "Drop point 14".
    pub title: String,
    /// "Why? (optional)".
    pub placeholder: String,
    pub save: String,
    pub cancel: String,
    /// "The point stays under “handled”.", or that the agent at work is told.
    pub foot: String,
}

pub fn drop_form(task: &BoardTask, point: &PointView) -> DropForm {
    DropForm {
        title: trf("ui.points.drop.title", &[("n", point.number.to_string())]),
        placeholder: tr("ui.points.drop.why"),
        save: tr("ui.points.gesture.drop"),
        cancel: tr("ui.points.cancel"),
        foot: match point.state {
            PointState::Doing => {
                let who = some_agent(task, point.open_round());
                trf("ui.points.hint.drop_doing", &[("who", who)])
            }
            _ => tr("ui.points.drop.foot"),
        },
    }
}

/// What `drop_point` takes: `None` when nothing was written.
pub fn reason(written: &str) -> Option<String> {
    let written = written.trim();
    (!written.is_empty()).then(|| written.to_owned())
}
