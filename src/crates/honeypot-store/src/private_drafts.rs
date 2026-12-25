//! `private/` of a task: the points the human keeps for themselves, and the review they are
//! writing.
//!
//! Files of their own and not lines of the journal, for the same reason as the private notes:
//! what is made from the journal cannot leak them. The caller holds the lock of the task.

use std::io;

use honeypot_core::{PrivatePoint, ReviewDraft};
use serde::Serialize;

use crate::{TaskLayout, read_json, write_json};

/// What became of a write in the draft of a review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftWrite {
    Written(ReviewDraft),
    /// Another device wrote since: this is what it wrote, and nothing changed.
    Stale(ReviewDraft),
}

/// In the order of the human. A file that does not read is an error, never an empty list:
/// writing over it would lose the points.
pub fn private_points(task: &TaskLayout) -> io::Result<Vec<PrivatePoint>> {
    Ok(read_json(&task.private_points())?.unwrap_or_default())
}

pub fn write_private_points(task: &TaskLayout, points: &[PrivatePoint]) -> io::Result<()> {
    write(task, &task.private_points(), &points)
}

pub fn review_draft(task: &TaskLayout) -> io::Result<ReviewDraft> {
    Ok(read_json(&task.review_draft())?.unwrap_or_default())
}

/// Keeps `draft` when its revision is the one on disk, which then goes up.
pub fn write_review_draft(task: &TaskLayout, draft: ReviewDraft) -> io::Result<DraftWrite> {
    let kept = review_draft(task)?;
    if kept.revision != draft.revision {
        return Ok(DraftWrite::Stale(kept));
    }
    let draft = ReviewDraft {
        revision: kept.revision + 1,
        ..draft
    };
    write(task, &task.review_draft(), &draft)?;
    Ok(DraftWrite::Written(draft))
}

fn write<T: Serialize>(task: &TaskLayout, path: &std::path::Path, value: &T) -> io::Result<()> {
    std::fs::create_dir_all(task.private_dir())?;
    write_json(path, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(id: &str) -> PrivatePoint {
        PrivatePoint {
            id: id.into(),
            at: "2026-12-01T08:00:00Z".parse().unwrap(),
            text: "Think about the names".into(),
            place: None,
        }
    }

    fn draft(revision: u64, message: &str) -> ReviewDraft {
        ReviewDraft {
            revision,
            message: message.into(),
            ..ReviewDraft::default()
        }
    }

    #[test]
    fn points_are_kept_in_their_order() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        assert!(private_points(&task).unwrap().is_empty());
        write_private_points(&task, &[point("b"), point("a")]).unwrap();
        assert_eq!(private_points(&task).unwrap(), [point("b"), point("a")]);
        assert!(dir.path().join("private/points.json").is_file());
    }

    #[test]
    fn a_broken_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        std::fs::create_dir(task.private_dir()).unwrap();
        std::fs::write(task.private_points(), "[{").unwrap();
        std::fs::write(task.review_draft(), "{").unwrap();
        assert!(private_points(&task).is_err());
        assert!(write_review_draft(&task, draft(0, "a")).is_err());
        assert_eq!(std::fs::read_to_string(task.review_draft()).unwrap(), "{");
    }

    #[test]
    fn the_last_writer_does_not_erase_what_another_device_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        assert_eq!(review_draft(&task).unwrap(), ReviewDraft::default());
        let phone = write_review_draft(&task, draft(0, "from the phone")).unwrap();
        assert_eq!(phone, DraftWrite::Written(draft(1, "from the phone")));
        let desktop = write_review_draft(&task, draft(0, "from the desktop")).unwrap();
        assert_eq!(desktop, DraftWrite::Stale(draft(1, "from the phone")));
        // Emptied, its revision still goes up.
        write_review_draft(&task, draft(1, "")).unwrap();
        assert_eq!(review_draft(&task).unwrap(), draft(2, ""));
    }
}
