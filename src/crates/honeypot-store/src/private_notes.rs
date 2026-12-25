//! `private-notes.json` of a task: what the human noted for themselves.
//!
//! A file of its own and not a line of the journal: whatever is made from the journal (threads,
//! prompts, digests, small jobs) cannot leak them.

use std::io;

use honeypot_core::PrivateNote;

use crate::{TaskLayout, read_json, write_json};

/// Oldest first. A file that does not read is an error, never an empty list: writing over it
/// would lose the notes.
pub fn private_notes(task: &TaskLayout) -> io::Result<Vec<PrivateNote>> {
    Ok(read_json(&task.private_notes())?.unwrap_or_default())
}

pub fn add_private_note(task: &TaskLayout, note: PrivateNote) -> io::Result<()> {
    let mut notes = private_notes(task)?;
    notes.push(note);
    write_json(&task.private_notes(), &notes)
}

/// `false`: there was no such note.
pub fn remove_private_note(task: &TaskLayout, id: &str) -> io::Result<bool> {
    let mut notes = private_notes(task)?;
    let before = notes.len();
    notes.retain(|n| n.id != id);
    if notes.len() == before {
        return Ok(false);
    }
    write_json(&task.private_notes(), &notes)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str) -> PrivateNote {
        PrivateNote {
            id: id.into(),
            at: "2026-12-01T08:00:00Z".parse().unwrap(),
            text: "Ask the team".into(),
            document: "audit".into(),
            version: 2,
            quote: "The cache is never emptied.".into(),
        }
    }

    #[test]
    fn notes_are_kept_and_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        assert!(private_notes(&task).unwrap().is_empty());
        add_private_note(&task, note("a")).unwrap();
        add_private_note(&task, note("b")).unwrap();
        assert!(remove_private_note(&task, "a").unwrap());
        assert!(!remove_private_note(&task, "a").unwrap());
        assert_eq!(private_notes(&task).unwrap(), [note("b")]);
    }

    #[test]
    fn a_broken_file_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        std::fs::write(task.private_notes(), "[{").unwrap();
        assert!(add_private_note(&task, note("a")).is_err());
        assert_eq!(std::fs::read_to_string(task.private_notes()).unwrap(), "[{");
    }
}
