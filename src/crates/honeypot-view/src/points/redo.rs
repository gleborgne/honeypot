//! "Do again": what is wrong, in a few words. The point waits for the human, no agent starts.

use honeypot_client::points::Judgement;
use honeypot_core::projection::PointView;
use honeypot_i18n::tr;

use super::noting::{PictureWords, picture_words};
use super::words::pictures;

/// Where the form is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedoIn {
    /// The list of the points, the Board, the phone.
    List,
    /// The review: the remark leaves with its answer.
    Review {
        /// The button of the answer is the short one, "Changes".
        narrow: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedoForm {
    /// "Do again", or "Complete the remark".
    pub title: String,
    /// The text to start from: the remark already given.
    pub text: String,
    pub placeholder: String,
    pub picture: PictureWords,
    pub save: String,
    pub cancel: String,
    /// "The point goes back to “To resume”. No agent starts."
    pub foot: String,
}

/// For "Do again", and for "Add to it" on a point that already has a remark.
pub fn redo_form(point: &PointView, place: RedoIn) -> RedoForm {
    let given = point.opinion().filter(|opinion| !opinion.good);
    let text = given.and_then(|opinion| opinion.note.clone());
    let text = text.unwrap_or_default();
    RedoForm {
        title: tr(match given {
            Some(_) => "ui.points.complete.title",
            None => "ui.points.redo.title",
        }),
        placeholder: tr("ui.points.redo.text"),
        picture: picture_words(!pictures(&text).is_empty()),
        text,
        save: tr("ui.points.note.save"),
        cancel: tr("ui.points.cancel"),
        foot: tr(match (place, given) {
            (RedoIn::Review { narrow: false }, _) => "ui.points.redo.foot_review",
            (RedoIn::Review { narrow: true }, _) => "ui.points.redo.foot_review_short",
            (RedoIn::List, Some(_)) => "ui.points.complete.foot",
            (RedoIn::List, None) => "ui.points.redo.foot",
        }),
    }
}

/// What `judge_point` needs for "It is good". `seen`: the version of the work on the screen.
pub fn good(seen: Option<String>) -> Judgement {
    Judgement {
        good: true,
        note: None,
        seen,
    }
}

/// The same for "Do again". A remark is not required: the point itself says what is wanted.
pub fn redo(note: &str, seen: Option<String>) -> Judgement {
    let note = note.trim();
    Judgement {
        good: false,
        note: (!note.is_empty()).then(|| note.to_owned()),
        seen,
    }
}
