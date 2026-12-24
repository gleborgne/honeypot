//! Brings a conversation from the folder of one account to the folder of another one, so that
//! the harness can resume it there. Only the files of that conversation are copied: never the
//! sign-in, the settings, nor another conversation.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use honeypot_core::HarnessKind;

/// Copies the conversation `session` of `harness`. `false`: it is not in `from`, and the agent
/// has to start another one.
pub fn carry(harness: HarnessKind, session: &str, from: &Path, to: &Path) -> io::Result<bool> {
    // It becomes a part of a path.
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if session.is_empty() || !session.chars().all(plain) || from == to {
        return Ok(false);
    }
    let found = match harness {
        // `projects/<working folder>/<session>.jsonl`, and a folder of the same name for its
        // sub-agents and its long results.
        HarnessKind::Claude => find(&from.join("projects"), 1, &|name| {
            name == format!("{session}.jsonl")
        })?,
        // `sessions/<year>/<month>/<day>/rollout-<date>-<session>.jsonl`.
        HarnessKind::Codex => find(&from.join("sessions"), 3, &|name| {
            name.starts_with("rollout-") && name.contains(session)
        })?,
        _ => None,
    };
    let Some(file) = found else {
        return Ok(false);
    };
    let target = to.join(file.strip_prefix(from).map_err(io::Error::other)?);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(&file, &target)?;
    let beside = file.with_extension("");
    if harness == HarnessKind::Claude && beside.is_dir() {
        copy_folder(&beside, &target.with_extension(""))?;
    }
    Ok(true)
}

/// The first file `wanted` accepts, `depth` folders below `dir`.
fn find(dir: &Path, depth: usize, wanted: &dyn Fn(&str) -> bool) -> io::Result<Option<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if depth > 0 && kind.is_dir() {
            if let Some(found) = find(&entry.path(), depth - 1, wanted)? {
                return Ok(Some(found));
            }
        } else if depth == 0 && kind.is_file() && entry.file_name().to_str().is_some_and(wanted) {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Links are left out: they could lead out of the conversation.
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join::<&OsStr>(&entry.file_name());
        if kind.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, path.file_name().unwrap().to_string_lossy().as_ref()).unwrap();
    }

    fn files(root: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(dir) = folders.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let path = path.strip_prefix(root).unwrap().to_string_lossy();
                    found.push(path.replace('\\', "/"));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_claude_conversation_is_carried_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a"), dir.path().join("b"));
        for path in [
            ".credentials.json",
            "settings.json",
            "projects/C--repo/s1.jsonl",
            "projects/C--repo/s1/subagents/x.jsonl",
            "projects/C--repo/s2.jsonl",
            "projects/D--other/s3.jsonl",
        ] {
            write(&from, path);
        }
        assert!(carry(HarnessKind::Claude, "s1", &from, &to).unwrap());
        assert_eq!(
            files(&to),
            [
                "projects/C--repo/s1.jsonl",
                "projects/C--repo/s1/subagents/x.jsonl"
            ]
        );
        assert!(!carry(HarnessKind::Claude, "s9", &from, &to).unwrap());
        assert!(!carry(HarnessKind::Claude, "../s1", &from, &to).unwrap());
        assert!(!carry(HarnessKind::Claude, "s1", &dir.path().join("none"), &to).unwrap());
    }

    #[test]
    fn a_codex_conversation_is_carried_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a"), dir.path().join("b"));
        let rollout = "sessions/2026/12/24/rollout-2026-12-24T10-00-00-0199-ab.jsonl";
        for path in [
            "auth.json",
            rollout,
            "sessions/2026/12/24/rollout-2026-12-24T10-00-00-0199-cd.jsonl",
        ] {
            write(&from, path);
        }
        assert!(carry(HarnessKind::Codex, "0199-ab", &from, &to).unwrap());
        assert_eq!(files(&to), [rollout]);
        assert!(!carry(HarnessKind::Pi, "0199-ab", &from, &to).unwrap());
    }
}
