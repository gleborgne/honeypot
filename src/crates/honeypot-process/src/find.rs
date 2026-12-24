//! Where the program of a command name is.

use std::path::{Path, PathBuf};

/// Finds a program on the `PATH`, like a shell would: on Windows, the extensions of
/// `PATHEXT` are tried (`claude` → `claude.cmd`). A path with a separator is only checked,
/// not searched. Then come the folders where the installers of the agents put their programs:
/// one installed while HoneyPot runs is not on the `PATH` HoneyPot was started with.
pub fn find_program(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).chain(install_dirs(|name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }));
    find_program_in(program, dirs)
}

/// The folders the installers of Claude Code, Codex, Antigravity and npm write in.
fn install_dirs(var: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let mut dirs: Vec<PathBuf> = home.iter().map(|home| home.join(".local/bin")).collect();
    if cfg!(windows) {
        if let Some(local) = var("LOCALAPPDATA") {
            dirs.push(local.join("Programs/OpenAI/Codex/bin"));
            dirs.push(local.join("agy/bin"));
        }
        dirs.extend(var("APPDATA").map(|roaming| roaming.join("npm")));
    }
    dirs
}

/// [`find_program`] in the given folders.
pub fn find_program_in(program: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let direct = Path::new(program);
    if direct.components().count() > 1 {
        return candidates(direct).into_iter().find(|p| p.is_file());
    }
    dirs.into_iter()
        .flat_map(|dir| candidates(&dir.join(program)))
        .find(|p| p.is_file())
}

/// The files a command name can be.
fn candidates(base: &Path) -> Vec<PathBuf> {
    if !cfg!(windows) || base.extension().is_some() {
        return vec![base.to_path_buf()];
    }
    // A file without an extension is not runnable on Windows.
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    exts.split(';')
        .filter(|e| !e.is_empty())
        .map(|ext| {
            let mut name = base.as_os_str().to_owned();
            name.push(ext.to_ascii_lowercase());
            PathBuf::from(name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::{SpawnSpec, SupervisedChild};

    #[test]
    fn finds_a_program_in_the_given_folders() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.cmd" } else { "tool" };
        std::fs::write(dir.path().join(name), "").unwrap();
        let folders = [PathBuf::from("/nope"), dir.path().to_path_buf()];
        assert_eq!(
            find_program_in("tool", folders),
            Some(dir.path().join(name))
        );
        assert_eq!(find_program_in("other", [dir.path().to_path_buf()]), None);
    }

    /// `tool`, installed by npm as `tool.cmd`.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_command_file_starts_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tool.cmd"), "@exit /b 7").unwrap();
        let name = dir.path().join("tool");
        let mut child = SupervisedChild::spawn(&SpawnSpec::new(name)).unwrap();
        assert_eq!(child.wait().await.unwrap().code(), Some(7));
    }

    #[test]
    fn a_program_just_installed_is_found_without_the_path() {
        let home = PathBuf::from("/home/someone");
        let dirs = install_dirs(|name| {
            ["USERPROFILE", "HOME"]
                .contains(&name)
                .then(|| home.clone())
        });
        assert_eq!(dirs, [home.join(".local/bin")]);
        assert!(install_dirs(|_| None).is_empty());
    }
}
