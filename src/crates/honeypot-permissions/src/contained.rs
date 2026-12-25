//! Where a path really leads: a name inside a folder may be a link to anywhere. Used for the
//! agents that only read, whose reads nobody else checks.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::{glob_match, within};

/// The most files looked at to know that a folder holds no way out.
const MAX_SEEN: usize = 50_000;

/// The folders an agent may read, and those its relative paths may start from.
pub(crate) struct Places {
    /// The folders it may read, without any link on the way.
    real: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Places {
    /// `reached`: the folders the agent went to before. A shell may still be in any of them.
    pub fn new(roots: &[PathBuf], reached: &BTreeSet<PathBuf>) -> Self {
        Self {
            real: roots.iter().filter_map(|root| real(root)).collect(),
            folders: roots.iter().chain(reached).cloned().collect(),
        }
    }

    /// The same, when one more folder may be the current one: `word` from any of the others.
    pub fn after_going_to(&self, word: &str) -> Self {
        let mut folders = self.folders.clone();
        for folder in &self.folders {
            let next = folder.join(word);
            if next.is_dir() && !folders.contains(&next) {
                folders.push(next);
            }
        }
        Self {
            real: self.real.clone(),
            folders,
        }
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    /// `path`, read as it is written, stays inside from every folder.
    pub fn hold(&self, path: &str) -> bool {
        self.folders.iter().all(|f| self.holds(&f.join(path)))
    }

    /// `word`, whose wildcards a shell replaces, stays inside from every folder.
    pub fn hold_word(&self, word: &str) -> bool {
        if !has_wildcard(word) {
            return self.hold(word);
        }
        let parts: Vec<Component> = Path::new(word).components().collect();
        let mut left = MAX_SEEN;
        self.folders
            .iter()
            .all(|folder| self.hold_names(folder.clone(), &parts, &mut left))
    }

    fn holds(&self, path: &Path) -> bool {
        real(path).is_some_and(|path| self.is_inside(&path))
    }

    fn is_inside(&self, real: &Path) -> bool {
        self.real.iter().any(|root| within(real, root))
    }

    fn hold_names(&self, at: PathBuf, parts: &[Component], left: &mut usize) -> bool {
        let Some((first, rest)) = parts.split_first() else {
            return self.holds(&at);
        };
        let name = first.as_os_str().to_string_lossy();
        if !has_wildcard(&name) {
            return self.hold_names(at.join(first), rest, left);
        }
        if !self.holds(&at) {
            return false;
        }
        if name == "**" {
            return !self.may_lead_out(vec![at]);
        }
        let pattern = widened(&name);
        // An older shell takes `..` for `.*`.
        if pattern.starts_with('.') && glob_match(&pattern, "..") {
            return false;
        }
        let Ok(entries) = std::fs::read_dir(&at) else {
            return true;
        };
        for entry in entries.flatten() {
            if *left == 0 {
                return false;
            }
            *left -= 1;
            let matches = glob_match(&pattern, &folded(&entry.file_name().to_string_lossy()));
            if matches && !self.hold_names(entry.path(), rest, left) {
                return false;
            }
        }
        true
    }

    /// Whether a link below one of `starts` leads out, or too many files to tell.
    pub fn may_lead_out(&self, starts: Vec<PathBuf>) -> bool {
        let mut left = MAX_SEEN;
        let mut seen = BTreeSet::new();
        let mut open = starts;
        while let Some(folder) = open.pop() {
            let folder = match followed(&folder) {
                Ok(folder) => folder,
                // It leads nowhere.
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) => return true,
            };
            if !self.is_inside(&folder) {
                return true;
            }
            if !folder.is_dir() || !seen.insert(folder.clone()) {
                continue;
            }
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                if left == 0 {
                    return true;
                }
                left -= 1;
                let kind = entry.file_type();
                if kind.map_or(true, |t| t.is_dir() || t.is_symlink()) {
                    open.push(entry.path());
                }
            }
        }
        false
    }
}

pub(crate) fn has_wildcard(word: &str) -> bool {
    word.contains(['*', '?', '['])
}

/// A pattern of `*` alone that matches at least what `name` does.
fn widened(name: &str) -> String {
    let known = name.split('[').next().unwrap_or(name);
    let mut pattern = folded(known).replace('?', "*");
    if known.len() < name.len() {
        pattern.push('*');
    }
    pattern
}

fn folded(name: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

/// `path` without any link, and without the mark that Windows adds.
fn followed(path: &Path) -> std::io::Result<PathBuf> {
    let full = path.canonicalize()?;
    let plain = full.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    Ok(plain.map(PathBuf::from).unwrap_or(full))
}

/// `path` without any link, as far as it exists. `None`: a link nobody can follow.
fn real(path: &Path) -> Option<PathBuf> {
    for known in path.ancestors() {
        if let Ok(full) = followed(known) {
            let rest = path.strip_prefix(known).ok()?;
            return Some(if rest.as_os_str().is_empty() {
                full
            } else {
                full.join(rest)
            });
        }
        if known.symlink_metadata().is_ok() {
            return None;
        }
    }
    Some(path.to_owned())
}
