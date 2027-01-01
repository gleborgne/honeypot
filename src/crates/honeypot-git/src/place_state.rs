//! What a screen shows of a directory where a task works, and what is kept between two looks at
//! it. Every agent at work makes the screens look again, and git takes longer to start than to
//! answer: a second look starts two programs, `status` and `for-each-ref`, and the rest is kept
//! as long as what they say of it is the same.
//!
//! For screens only. What commits, merges or sends reads [`Repo::work_state`], which keeps
//! nothing.

use std::collections::VecDeque;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::bases::Remotes;
use crate::work_state::{ChangedPath, Commits, Lines, Tips, WorkState};
use crate::{Repo, Result};

#[cfg(test)]
mod tests;

/// Repositories, and directories of each one. The ones looked at last stay.
const REPOSITORIES: usize = 32;
const DIRECTORIES: usize = 32;
/// Lists of files longer than this are counted again each time.
const MAX_FILES: usize = 5_000;
/// The settings of the person are in several files (`~/.gitconfig`, those it includes): only the
/// one of the repository is watched, the others are seen after this long.
const SETTINGS: Duration = Duration::from_secs(60);
/// A file written this lately may be written again without another date.
const JUST_WRITTEN: Duration = Duration::from_secs(2);

/// What [`place_state`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceState {
    pub work: WorkState,
    /// The address of the remote its branch goes to. It may hold a password: never show it.
    pub remote_url: Option<String>,
}

/// What git says of the working tree whose top-level directory is `top`. Read-only.
pub fn place_state(top: &Path) -> Result<PlaceState> {
    let repo = Repo::at(top);
    let kept = Kept::of(top);
    let (work, remotes) = match repo.look(Some(&kept)) {
        Ok(found) => found,
        // Why, in the words of `open` when it is no repository at all.
        Err(error) => return Err(Repo::open(top).err().unwrap_or(error)),
    };
    let remote_url = remotes
        .of(work.branch.as_deref().unwrap_or_default())
        .and_then(|remote| kept.url(&repo, &remotes, remote));
    Ok(PlaceState { work, remote_url })
}

/// What was read of `dir`, or of another working tree of its repository, is read again.
pub(crate) fn forget(dir: &Path) {
    let shared = Place::of(dir).shared;
    let mut all = repositories();
    if let Some(known) = all.iter_mut().find(|known| known.shared == shared) {
        // A look that began before does not find its number: it brings back nothing old.
        *known = Repository::new(shared);
    }
}

static KNOWN: Mutex<VecDeque<Repository>> = Mutex::new(VecDeque::new());

fn repositories() -> MutexGuard<'static, VecDeque<Repository>> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A repository, whatever its number of working trees.
struct Repository {
    shared: PathBuf,
    /// Another one each time it is forgotten.
    number: u64,
    settings: Option<Settings>,
    directories: VecDeque<Directory>,
}

impl Repository {
    fn new(shared: PathBuf) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            shared,
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            settings: None,
            directories: VecDeque::new(),
        }
    }
}

struct Settings {
    stamp: Stamp,
    read: Instant,
    remotes: Remotes,
    /// The addresses only git could tell (`insteadOf`), by remote.
    urls: Vec<(String, Option<String>)>,
}

#[derive(Default)]
struct Directory {
    dir: PathBuf,
    commits: Option<(Tips, Commits)>,
    lines: Option<(u64, Lines)>,
}

/// The size and the date of the settings of a repository and of one of its working trees.
type Stamp = [Option<(u64, SystemTime)>; 2];

/// Where git keeps what it knows of a working tree.
struct Place {
    /// For this working tree alone.
    own: PathBuf,
    /// For all those of the repository.
    shared: PathBuf,
}

impl Place {
    /// Starts no program. A directory that is no repository is one of its own.
    fn of(dir: &Path) -> Self {
        let git = dir.join(".git");
        let pointed = |file: &Path, from: &Path| {
            let text = fs::read_to_string(file).ok()?;
            let text = text.strip_prefix("gitdir:").unwrap_or(&text).trim();
            (!text.is_empty()).then(|| from.join(text))
        };
        let own = pointed(&git, dir).unwrap_or(git);
        let shared = pointed(&own.join("commondir"), &own).unwrap_or_else(|| own.clone());
        let shared = fs::canonicalize(&shared).unwrap_or(shared);
        Self { own, shared }
    }

    fn stamp(&self) -> Stamp {
        let of = |file: PathBuf| {
            let meta = fs::metadata(file).ok()?;
            Some((meta.len(), meta.modified().ok()?))
        };
        [
            of(self.shared.join("config")),
            of(self.own.join("config.worktree")),
        ]
    }
}

/// What may be known of one working tree, for one look at it.
pub(crate) struct Kept {
    dir: PathBuf,
    /// [`Repository::number`], and the settings, before anything is read.
    number: u64,
    stamp: Stamp,
}

impl Kept {
    fn of(dir: &Path) -> Self {
        let place = Place::of(dir);
        let stamp = place.stamp();
        let mut all = repositories();
        let at = all.iter().position(|known| known.shared == place.shared);
        let known = at.and_then(|at| all.remove(at));
        let known = known.unwrap_or_else(|| Repository::new(place.shared));
        let number = known.number;
        all.push_front(known);
        all.truncate(REPOSITORIES);
        Self {
            dir: dir.to_owned(),
            number,
            stamp,
        }
    }

    /// What `pick` finds in what is known.
    fn known<T>(&self, pick: impl FnOnce(&Repository) -> Option<T>) -> Option<T> {
        let all = repositories();
        pick(all.iter().find(|known| known.number == self.number)?)
    }

    /// Changes what is known, unless one of our actions made it old meanwhile.
    fn keep(&self, change: impl FnOnce(&mut Repository)) {
        let mut all = repositories();
        if let Some(known) = all.iter_mut().find(|known| known.number == self.number) {
            change(known);
        }
    }

    fn keep_here(&self, change: impl FnOnce(&mut Directory)) {
        self.keep(|known| {
            let all = &mut known.directories;
            let at = all.iter().position(|known| known.dir == self.dir);
            let mut here = (at.and_then(|at| all.remove(at))).unwrap_or_else(|| Directory {
                dir: self.dir.clone(),
                ..Directory::default()
            });
            change(&mut here);
            all.push_front(here);
            all.truncate(DIRECTORIES);
        });
    }

    fn here<T>(&self, pick: impl FnOnce(&Directory) -> Option<T>) -> Option<T> {
        self.known(|known| pick(known.directories.iter().find(|d| d.dir == self.dir)?))
    }

    fn settings<T>(&self, pick: impl FnOnce(&Settings) -> Option<T>) -> Option<T> {
        self.known(|known| {
            let settings = known.settings.as_ref()?;
            let fresh = settings.stamp == self.stamp && settings.read.elapsed() < SETTINGS;
            fresh.then(|| pick(settings)).flatten()
        })
    }

    pub fn remotes(&self) -> Option<Remotes> {
        self.settings(|settings| Some(settings.remotes.clone()))
    }

    pub fn keep_remotes(&self, remotes: &Remotes) {
        self.keep(|known| {
            known.settings = Some(Settings {
                stamp: self.stamp,
                read: Instant::now(),
                remotes: remotes.clone(),
                urls: Vec::new(),
            });
        });
    }

    /// The address of a remote; `None` when git does not give it.
    fn url(&self, repo: &Repo, remotes: &Remotes, remote: &str) -> Option<String> {
        if let Some(url) = remotes.url(remote) {
            return Some(url.to_owned());
        }
        let known = self.settings(|settings| {
            let mut urls = settings.urls.iter();
            urls.find(|(name, _)| name == remote)
                .map(|(_, url)| url.clone())
        });
        known.unwrap_or_else(|| {
            let url = repo.url_of(remotes, remote).ok();
            self.keep(|known| {
                if let Some(settings) = &mut known.settings {
                    settings.urls.retain(|(name, _)| name != remote);
                    settings.urls.push((remote.to_owned(), url.clone()));
                }
            });
            url
        })
    }

    pub fn commits(&self, tips: &Tips) -> Option<Commits> {
        self.here(|here| {
            let (known, commits) = here.commits.as_ref()?;
            (known == tips).then(|| commits.clone())
        })
    }

    pub fn keep_commits(&self, tips: Tips, commits: &Commits) {
        self.keep_here(|here| here.commits = Some((tips, commits.clone())));
    }

    /// The changed files as they are on the disk; `None` when they may change without a trace.
    pub fn seen(&self, root: &Path, status: &str, files: &[ChangedPath]) -> Option<u64> {
        if files.len() > MAX_FILES {
            return None;
        }
        let now = SystemTime::now();
        let mut hash = DefaultHasher::new();
        // The settings say how lines are compared.
        (status, self.stamp).hash(&mut hash);
        for file in files {
            let meta = fs::symlink_metadata(root.join(&file.path)).ok();
            let written = meta.as_ref().and_then(|meta| meta.modified().ok());
            if let Some(written) = written {
                let age = now.duration_since(written).unwrap_or_default();
                if age < JUST_WRITTEN {
                    return None;
                }
            }
            (meta.map(|meta| meta.len()), written).hash(&mut hash);
        }
        Some(hash.finish())
    }

    pub fn lines(&self, seen: u64) -> Option<Lines> {
        self.here(|here| {
            let (known, lines) = here.lines.as_ref()?;
            (*known == seen).then(|| lines.clone())
        })
    }

    pub fn keep_lines(&self, seen: u64, lines: &Lines) {
        self.keep_here(|here| here.lines = Some((seen, lines.clone())));
    }
}
