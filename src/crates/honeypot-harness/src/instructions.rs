//! The system prompt of a session as a file, for the harnesses that read one.

use std::path::{Path, PathBuf};

use crate::{HarnessError, SessionSpec};

/// The private folder of a session, which must be a full path: the harness runs elsewhere.
pub(crate) fn session_folder<'a>(
    spec: &'a SessionSpec,
    harness: &str,
) -> Result<&'a Path, HarnessError> {
    spec.session_dir
        .as_deref()
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| {
            HarnessError::Spawn(format!("{harness} needs an absolute session directory"))
        })
}

/// Writes the system prompt, and the other folders of the agent, which the harness has no option
/// for. `None`: there is nothing to say.
pub(crate) fn write(spec: &SessionSpec, folder: &Path) -> Result<Option<PathBuf>, HarnessError> {
    let prompt = spec.system_prompt.as_deref().map(str::trim);
    let mut text = prompt.unwrap_or_default().to_owned();
    let others = spec.additional_dirs.iter().filter(|d| **d != spec.workdir);
    let others: Vec<String> = others.map(|d| format!("- `{}`\n", d.display())).collect();
    if !others.is_empty() {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str("You also have access to these directories (use absolute paths):\n\n");
        text.push_str(&others.concat());
    }
    if text.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(folder)?;
    let file = folder.join("honeypot-instructions.md");
    std::fs::write(&file, text)?;
    Ok(Some(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_holds_the_prompt_and_the_other_folders() {
        let folder = tempfile::tempdir().unwrap();
        let mut spec = SessionSpec::default();
        assert_eq!(write(&spec, folder.path()).unwrap(), None);
        spec.system_prompt = Some("Be brief.\n".into());
        spec.workdir = "/repo".into();
        spec.additional_dirs = vec!["/repo".into(), "/other".into()];
        let file = write(&spec, folder.path()).unwrap().unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        assert!(text.starts_with("Be brief.\n\nYou also"), "{text}");
        assert!(text.ends_with(":\n\n- `/other`\n"), "{text}");
    }
}
