//! What the screens show of a document: what to know first, what changed between two versions,
//! what its links open and what the human does with a passage. Pure functions over the client data.

mod blocks;
mod diff;
mod drawn;
mod groups;
mod passage;
mod questions;
mod reading;
mod remarks;

pub use blocks::{Block, BlockKind, OutlineTitle, blocks, outline, untitled};
pub use diff::{Compared, ComparedPart, WordChange, WordPiece, compare};
pub use drawn::{Drawn, Run, Shown, compared_outline};
pub use groups::{DocumentGroup, document_groups};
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
pub use remarks::{
    RemarksBar, Spot, again, locate, new_remark, remark_form, remark_words, remarks_bar,
    remarks_count, remarks_deleted, remarks_sent, remarks_unsent, send_remarks, stack,
};

#[cfg(test)]
mod passage_tests;
#[cfg(test)]
mod tests;
