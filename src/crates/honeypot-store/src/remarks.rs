//! `private/remarks.json` of a task: the remarks the human has not sent yet. Not lines of the
//! journal: no agent reads them before they leave. The caller holds the lock of the task.

use std::io;

use honeypot_core::Remark;

use crate::{TaskLayout, read_json, write_json};

/// Oldest first. A file that does not read is an error, never an empty list: writing over it
/// would lose the remarks.
pub fn remarks(task: &TaskLayout) -> io::Result<Vec<Remark>> {
    Ok(read_json(&task.remarks())?.unwrap_or_default())
}

pub fn write_remarks(task: &TaskLayout, remarks: &[Remark]) -> io::Result<()> {
    std::fs::create_dir_all(task.private_dir())?;
    write_json(&task.remarks(), &remarks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_is_an_error_not_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskLayout::at(dir.path());
        assert!(remarks(&task).unwrap().is_empty());
        write_remarks(&task, &[]).unwrap();
        assert!(remarks(&task).unwrap().is_empty());
        std::fs::write(task.remarks(), "[{").unwrap();
        assert!(remarks(&task).is_err());
    }
}
