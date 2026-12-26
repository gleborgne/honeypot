//! What the service refuses in a review, in words, and what the human can do then. Nothing was
//! sent, and nothing written is lost.

use honeypot_client::ClientError;
use honeypot_i18n::tr;

use super::Review;

/// What was asked of the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answering {
    Approve,
    Corrections,
    /// The diff of a request.
    Diff,
    /// Closing the task, once its review is approved.
    Close,
}

/// What a button of a refusal does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Reads the guide again, then opens the three choices.
    Choose,
    /// Reads the draft again and shows it: [`super::Writing::read`], [`super::Writing::take_other`].
    TakeOther,
    /// Reads the draft again, then [`super::Writing::keep_mine`].
    KeepMine,
    /// Reads the guide and the code again, and shows them.
    Look,
    /// Sends the same answer, about the code that is on the screen: [`super::can_send_anyway`].
    SendAnyway,
    /// All the code of the task: [`super::Writing::whole`].
    WholeCode,
    /// Leaves the review for the page of the task.
    Leave,
    /// The message of the corrections takes the keyboard.
    Write,
    /// The same call again.
    Retry,
    /// Closes the message.
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusalButton {
    pub way: Way,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub text: String,
    /// The main one first.
    pub buttons: Vec<RefusalButton>,
}

/// The stable code of a refusal. The demo says "not found" for a review that no longer waits.
pub(super) fn code(error: &ClientError) -> Option<&str> {
    match error {
        ClientError::Api { code, .. } => Some(code),
        ClientError::NotFound(_) => Some("unknown_request"),
        _ => None,
    }
}

/// Whether this refusal of "approve and close" came once the review was approved: the run was
/// still ending. Only closing the task is left to do again.
pub fn is_approved(error: &ClientError) -> bool {
    code(error) == Some("still_finishing")
}

/// Whether the code is no longer the one of the answer: the one of now is shown before anything
/// is sent again.
pub fn is_other_code(error: &ClientError) -> bool {
    matches!(code(error), Some("code_changed" | "hand_edits"))
}

pub fn refusal(review: &Review<'_>, asked: Answering, error: &ClientError) -> Refusal {
    let say = |key: &str, ways: &[(Way, &str)]| Refusal {
        text: tr(key),
        buttons: (ways.iter())
            .map(|(way, key)| RefusalButton {
                way: *way,
                label: tr(key),
            })
            .collect(),
    };
    let leave = (Way::Leave, "ui.points.task.open");
    let close = (Way::Close, "ui.guided.close");
    match code(error) {
        Some("open_points") => say(
            "ui.guided.refused.open",
            &[(Way::Choose, "ui.guided.refused.choose")],
        ),
        // What the choice was about is settled: the way on is the review as it is now.
        Some("nothing_open") => say(
            "ui.guided.refused.settled",
            &[(Way::Look, "ui.review.fresh.look")],
        ),
        Some("draft_changed") => say(
            "ui.guided.conflict",
            &[
                (Way::TakeOther, "ui.guided.conflict.take"),
                (Way::KeepMine, "ui.guided.conflict.keep"),
            ],
        ),
        _ if is_other_code(error) => {
            let anyway = match asked {
                Answering::Approve => "ui.review.fresh.approve",
                _ => "ui.review.fresh.send",
            };
            say(
                "ui.guided.refused.code",
                &[
                    (Way::Look, "ui.review.fresh.look"),
                    (Way::SendAnyway, anyway),
                ],
            )
        }
        Some("code_gone") => say(
            "ui.guided.code_gone",
            &[(Way::WholeCode, "ui.guided.refused.whole")],
        ),
        Some("unknown_request" | "already_answered") => say("ui.guided.refused.over", &[leave]),
        Some("review_stops") => {
            // The points can still be kept apart, by an approval.
            let choose = (Way::Choose, "ui.guided.open.new_task");
            match review.open_points().is_empty() {
                true => say("ui.guided.refused.stops", &[close]),
                false => say("ui.guided.refused.stops", &[choose, close]),
            }
        }
        Some("invalid_points") => say(
            "ui.guided.nothing_to_send",
            &[(Way::Write, "ui.guided.refused.write")],
        ),
        _ => Refusal {
            text: error.to_string(),
            buttons: say("", &[(Way::Retry, "ui.pr.retry"), close]).buttons,
        },
    }
}
