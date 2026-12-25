//! `ignored-files.json` of a task: the unpublished files the human does not want to hear about.

use std::collections::BTreeSet;
use std::io;

use crate::{TaskLayout, read_json, write_json};

/// Their paths, as they were proposed.
pub fn ignored_files(task: &TaskLayout) -> io::Result<BTreeSet<String>> {
    Ok(read_json(&task.ignored_files())?.unwrap_or_default())
}

pub fn ignore_file(task: &TaskLayout, path: &str) -> io::Result<()> {
    let mut ignored = ignored_files(task)?;
    if ignored.insert(path.to_owned()) {
        write_json(&task.ignored_files(), &ignored)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ignored_file_stays_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        assert!(ignored_files(&task).unwrap().is_empty());
        ignore_file(&task, "notes.md").unwrap();
        ignore_file(&task, "notes.md").unwrap();
        let known = BTreeSet::from(["notes.md".to_owned()]);
        assert_eq!(ignored_files(&task).unwrap(), known);
    }
}
