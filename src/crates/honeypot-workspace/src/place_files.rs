//! The files of a place, read and written for a client. The path comes from the network: it never leaves
//! the place, whatever the links on the way, and never enters `.git`.

use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf};

/// Larger files are not sent.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// A NUL byte in the first ones makes a file binary, as for git.
const BINARY_PROBE: usize = 8000;
/// Entries visited when git is not there to list the files.
const MAX_VISITED: usize = 50_000;

#[derive(Debug, thiserror::Error)]
pub enum PlaceFileError {
    /// Absolute, outside of the place, or in `.git`.
    #[error("this path is not in the place: {0:?}")]
    Refused(String),
    /// Someone else wrote it, or removed it, since the client read it.
    #[error("the file changed since it was read")]
    Changed,
    /// Over [`MAX_FILE_BYTES`], or a NUL byte in it: it could not be read back as text.
    #[error("this text cannot be saved in the file")]
    NotText,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

type Result<T> = std::result::Result<T, PlaceFileError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Relative to the place, with `/`.
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Binary,
    TooLarge(u64),
    /// Nothing there, or not a file.
    Missing,
}

/// The real path of `path` (relative, with `/`; `""` is the place itself). `None`: nothing
/// there. The answer holds no link any more: read it, not the path that was asked for.
pub fn resolve(root: &Path, path: &str) -> Result<Option<PathBuf>> {
    let refused = || PlaceFileError::Refused(path.to_owned());
    if !path.is_empty() && !path.split('/').all(is_plain_name) {
        return Err(refused());
    }
    let root = root.canonicalize()?;
    // The deepest part that exists: a link there may lead anywhere.
    let mut known = root.join(path);
    let mut exists = true;
    let real = loop {
        match known.canonicalize() {
            Ok(real) => break real,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                exists = false;
                if !known.pop() {
                    return Err(refused());
                }
            }
            Err(e) => return Err(e.into()),
        }
    };
    let inside = real.strip_prefix(&root).map_err(|_| refused())?;
    // Under another name: a link, or a short name of Windows (`GIT~1`).
    let in_git = inside.components().any(|c| match c {
        Component::Normal(name) => is_git_dir(&name.to_string_lossy()),
        _ => true,
    });
    if in_git {
        return Err(refused());
    }
    Ok(exists.then_some(real))
}

/// One component of a path that can only go down.
fn is_plain_name(name: &str) -> bool {
    let forbidden = |c: char| c == '\0' || (cfg!(windows) && matches!(c, '\\' | ':'));
    !matches!(name, "" | "." | "..") && !name.contains(forbidden) && !is_git_dir(name)
}

/// Windows drops the final dots and spaces of a name.
fn is_git_dir(name: &str) -> bool {
    name.trim_end_matches(['.', ' '])
        .eq_ignore_ascii_case(".git")
}

/// What a folder holds, folders first, then by name; `None` when it is not a folder.
pub fn list_folder(root: &Path, path: &str) -> Result<Option<Vec<Entry>>> {
    let Some(dir) = resolve(root, path)?.filter(|p| p.is_dir()) else {
        return Ok(None);
    };
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        // Not text: no client could ask for it.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_git_dir(&name) {
            continue;
        }
        let path = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}/{name}")
        };
        let kind = entry.file_type()?;
        // A link opens as a folder only when it stays in the place.
        let is_dir = if kind.is_symlink() {
            matches!(resolve(root, &path), Ok(Some(real)) if real.is_dir())
        } else {
            kind.is_dir()
        };
        entries.push(Entry { name, path, is_dir });
    }
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
    Ok(Some(entries))
}

pub fn read_file(root: &Path, path: &str) -> Result<Content> {
    let Some(real) = resolve(root, path)? else {
        return Ok(Content::Missing);
    };
    // Before opening: a pipe would wait for ever.
    if !real.is_file() {
        return Ok(Content::Missing);
    }
    let file = match fs::File::open(real) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Content::Missing),
        Err(e) => return Err(e.into()),
    };
    let size = file.metadata()?.len();
    if size > MAX_FILE_BYTES {
        return Ok(Content::TooLarge(size));
    }
    let mut bytes = Vec::new();
    // It may grow meanwhile.
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes)?;
    if bytes.iter().take(BINARY_PROBE).any(|b| *b == 0) {
        return Ok(Content::Binary);
    }
    Ok(Content::Text(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }))
}

/// Replaces the text of a file that exists, when it still holds `was`: an agent may be writing in
/// the same place. In place, not by a renamed copy: the file keeps its rights, and git never
/// sees another one next to it.
pub fn write_file(root: &Path, path: &str, was: &str, text: &str) -> Result<()> {
    if text.len() as u64 > MAX_FILE_BYTES || text.contains('\0') {
        return Err(PlaceFileError::NotText);
    }
    let real = resolve(root, path)?.filter(|real| real.is_file());
    let real = real.ok_or(PlaceFileError::Changed)?;
    // A file that is not valid UTF-8 never matches: saving it would lose what was not read.
    if fs::metadata(&real)?.len() != was.len() as u64 || fs::read(&real)? != was.as_bytes() {
        return Err(PlaceFileError::Changed);
    }
    fs::write(real, text)?;
    Ok(())
}

/// The files of a folder without git whose path contains `text`, whatever the case. Links are
/// not followed.
pub fn find_files(root: &Path, text: &str, limit: usize) -> Vec<String> {
    let wanted = text.to_lowercase();
    let mut found = Vec::new();
    let mut visited = 0;
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = folders.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            visited += 1;
            if visited > MAX_VISITED || found.len() >= limit {
                found.sort();
                return found;
            }
            let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else {
                continue;
            };
            let path = format!("{prefix}{name}");
            if kind.is_dir() && !is_git_dir(&name) {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() && path.to_lowercase().contains(&wanted) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, path: &str, content: impl AsRef<[u8]>) {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// `place/` with a few files, next to `outside/secret.txt`.
    fn lab() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let place = tmp.path().join("place");
        write(&place, "src/main.rs", "fn main() {}\n");
        write(&place, "src/Zed/a.rs", "");
        write(&place, "README.md", "# Hi\n");
        write(&place, "apple.txt", "x");
        write(&place, ".gitignore", "x");
        write(&place, ".git/config", "[remote] secret");
        write(tmp.path(), "outside/secret.txt", "secret");
        (tmp, place)
    }

    fn assert_refused(place: &Path, path: &str) {
        let refused = |r: &PlaceFileError| matches!(r, PlaceFileError::Refused(_));
        assert!(read_file(place, path).is_err_and(|e| refused(&e)), "{path}");
        assert!(
            list_folder(place, path).is_err_and(|e| refused(&e)),
            "{path}"
        );
    }

    #[test]
    fn paths_that_climb_or_start_elsewhere_are_refused() {
        let (tmp, place) = lab();
        for path in [
            "..",
            "../outside/secret.txt",
            "src/../../outside/secret.txt",
            "src/..",
            "./README.md",
            "/etc/passwd",
            "//server/share/x",
            "src//main.rs",
            "src/",
            "README.md\0",
        ] {
            assert_refused(&place, path);
        }
        let absolute = tmp.path().join("outside/secret.txt");
        let absolute = absolute.to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            for path in [
                absolute.as_str(),
                "C:/Windows/win.ini",
                "C:secret.txt",
                "c:",
                r"..\outside\secret.txt",
                r"src\main.rs",
                r"\\?\C:\Windows",
                "README.md::$DATA",
            ] {
                assert_refused(&place, path);
            }
        } else {
            assert_refused(&place, &absolute);
        }
    }

    #[test]
    fn the_git_folder_is_out_of_reach() {
        let (_tmp, place) = lab();
        write(&place, "vendor/lib/.git/config", "x");
        for path in [
            ".git",
            ".git/config",
            ".GIT/config",
            ".git./config",
            ".git /config",
            "vendor/lib/.git/config",
        ] {
            assert_refused(&place, path);
        }
        // The short name, where the disk makes them.
        #[cfg(windows)]
        assert!(!matches!(
            read_file(&place, "GIT~1/config"),
            Ok(Content::Text(_))
        ));
        let names = |path| {
            let entries = list_folder(&place, path).unwrap().unwrap();
            entries.into_iter().map(|e| e.name).collect::<Vec<_>>()
        };
        assert_eq!(
            names(""),
            ["src", "vendor", ".gitignore", "apple.txt", "README.md"]
        );
        assert!(names("vendor/lib").is_empty());
        assert_eq!(find_files(&place, "config", 10), Vec::<String>::new());
    }

    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) {
        // A junction: a symlink needs rights that a developer may not have.
        let done = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    #[cfg(unix)]
    fn link_dir(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[test]
    fn links_cannot_leave_the_place() {
        let (tmp, place) = lab();
        link_dir(&tmp.path().join("outside"), &place.join("out"));
        link_dir(&place.join(".git"), &place.join("hidden"));
        link_dir(&place.join("src"), &place.join("inside"));
        assert_refused(&place, "out");
        assert_refused(&place, "out/secret.txt");
        assert_refused(&place, "out/not-there.txt");
        assert_refused(&place, "hidden/config");
        assert!(matches!(
            read_file(&place, "inside/main.rs"),
            Ok(Content::Text(_))
        ));
        let entries = list_folder(&place, "").unwrap().unwrap();
        let dir = |name: &str| entries.iter().find(|e| e.name == name).unwrap().is_dir;
        assert!(dir("inside") && !dir("out") && !dir("hidden"));
        assert!(find_files(&place, "secret", 10).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_outside_is_refused() {
        let (tmp, place) = lab();
        let secret = tmp.path().join("outside/secret.txt");
        std::os::unix::fs::symlink(secret, place.join("s.txt")).unwrap();
        assert_refused(&place, "s.txt");
    }

    #[test]
    fn folders_files_and_what_they_hold() {
        let (_tmp, place) = lab();
        let entries = list_folder(&place, "src").unwrap().unwrap();
        let seen: Vec<(&str, bool)> = entries
            .iter()
            .map(|e| (e.path.as_str(), e.is_dir))
            .collect();
        assert_eq!(seen, [("src/Zed", true), ("src/main.rs", false)]);
        assert_eq!(list_folder(&place, "nowhere").unwrap(), None);
        assert_eq!(list_folder(&place, "README.md").unwrap(), None);

        write(&place, "logo.png", [137, 80, 0, 1]);
        write(&place, "latin.txt", [b'a', 0xe9]);
        let big = usize::try_from(MAX_FILE_BYTES).unwrap();
        write(&place, "limit.txt", vec![b'a'; big]);
        write(&place, "big.txt", vec![b'a'; big + 1]);
        let read = |path| read_file(&place, path).unwrap();
        assert_eq!(read("README.md"), Content::Text("# Hi\n".into()));
        assert_eq!(read("logo.png"), Content::Binary);
        assert_eq!(read("latin.txt"), Content::Text("a\u{fffd}".into()));
        assert!(matches!(read("limit.txt"), Content::Text(_)));
        assert_eq!(read("big.txt"), Content::TooLarge(MAX_FILE_BYTES + 1));
        assert_eq!(read("src"), Content::Missing);
        assert_eq!(read("src/none.rs"), Content::Missing);
        assert_eq!(read("README.md/x"), Content::Missing);

        assert_eq!(find_files(&place, "ZED/", 10), ["src/Zed/a.rs"]);
        assert_eq!(find_files(&place, "", 2).len(), 2);
    }

    #[test]
    fn a_file_is_saved_only_over_the_text_that_was_read() {
        let (tmp, place) = lab();
        let on_disk = |path: &str| fs::read(place.join(path)).unwrap();
        write_file(&place, "README.md", "# Hi\n", "# Hello\r\n").unwrap();
        assert_eq!(on_disk("README.md"), b"# Hello\r\n");

        let changed = |path, was| {
            let done = write_file(&place, path, was, "mine");
            assert!(matches!(done, Err(PlaceFileError::Changed)), "{path}");
        };
        // Written by someone else, gone, a folder, and a text that was read with losses.
        changed("README.md", "# Hi\n");
        changed("none.md", "");
        changed("src", "");
        write(&place, "latin.md", [b'a', 0xe9]);
        changed("latin.md", "a\u{fffd}");
        assert_eq!(on_disk("README.md"), b"# Hello\r\n");
        assert_eq!(on_disk("latin.md"), [b'a', 0xe9]);
        assert!(!place.join("none.md").exists());

        let big = "a".repeat(usize::try_from(MAX_FILE_BYTES).unwrap() + 1);
        for text in ["a\0b", &big] {
            let done = write_file(&place, "README.md", "# Hello\r\n", text);
            assert!(matches!(done, Err(PlaceFileError::NotText)));
        }

        link_dir(&tmp.path().join("outside"), &place.join("out"));
        for path in ["../outside/secret.txt", "out/secret.txt", ".git/config"] {
            let done = write_file(&place, path, "secret", "mine");
            assert!(matches!(done, Err(PlaceFileError::Refused(_))), "{path}");
        }
        assert_eq!(
            fs::read(tmp.path().join("outside/secret.txt")).unwrap(),
            b"secret"
        );
    }
}
