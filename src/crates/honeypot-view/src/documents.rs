//! What the screens show of a document: what to know first, what changed between two versions,
//! what its links open and what the human does with a passage. Pure functions over the client data.

mod diff;
mod passage;
mod questions;
mod reading;

pub use diff::{Compared, ComparedPart, WordChange, WordPiece, compare};
pub use passage::{
    Confirmed, Gesture, GestureForm, See, Target, confirmed, gesture_form, gestures, link_passages,
    reaction, target,
};
pub use questions::{Answered, Choice, QuestionCard, question_card};
pub(crate) use questions::{answer_words, standing_answer};
pub use reading::{
    Comparing, Header, OldVersion, SinceRead, ToDecide, TopBox, Tracking, VersionLine, comparing,
    header, stale_words, top_box, tracked_items, tracking_choices, version_lines,
};

#[cfg(test)]
mod passage_tests;
#[cfg(test)]
mod tests;
