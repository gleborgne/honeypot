//! The places where a task works: the repositories of its linked projects, then those of the
//! worktrees of its runs. Only this list says which directories belong to a task.

use std::path::{Path, PathBuf};

use honeypot_core::ProjectId;

use crate::release::{Names, ReleaseTarget};

/// A repository of a linked project.
#[derive(Debug, Clone)]
pub struct ProjectRepo {
    pub project: ProjectId,
    pub project_name: String,
    pub repo: String,
    pub dir: PathBuf,
}

/// A run of the task, and the project it was launched for.
#[derive(Debug, Clone)]
pub struct TaskRun {
    pub project: ProjectId,
    pub target: ReleaseTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    Project,
    Worktree,
}

/// One directory where a task works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Opaque, stable, made of letters and digits.
    pub id: String,
    pub kind: PlaceKind,
    /// Name of the project or of the worktree, with the repository when there are several.
    pub name: String,
    pub project: ProjectId,
    /// Top of the repository, or the folder itself without git.
    pub dir: PathBuf,
    pub is_git: bool,
}

impl Place {
    /// The directory as people write it.
    pub fn shown_dir(&self) -> String {
        plain(&self.dir)
    }

    /// True when an agent working in `dir` works here.
    pub fn holds(&self, dir: &Path) -> bool {
        same_dir(&self.dir, dir) || same_dir(&self.dir, &top_of(dir).0)
    }
}

/// The directories of a task that exist: the linked projects first, each one once.
pub fn places_of(projects: &[ProjectRepo], runs: &[TaskRun]) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    let mut add = |place: Place| {
        if !places.iter().any(|p| same_dir(&p.dir, &place.dir)) {
            places.push(place);
        }
    };
    for repo in projects.iter().filter(|r| r.dir.is_dir()) {
        let several = projects
            .iter()
            .filter(|r| r.project == repo.project)
            .count()
            > 1;
        let (dir, is_git) = top_of(&repo.dir);
        add(Place {
            id: place_id("project", repo.project.as_str(), &repo.repo),
            kind: PlaceKind::Project,
            name: name_of(&repo.project_name, &repo.repo, several),
            project: repo.project.clone(),
            dir,
            is_git,
        });
    }
    for run in runs {
        for set in Names::all(&run.target) {
            let repos: Vec<_> = run
                .target
                .repos
                .iter()
                .map(|repo| (repo, set.worktrees.join(&repo.name)))
                .filter(|(_, dir)| dir.is_dir())
                .collect();
            for (repo, dir) in &repos {
                let owner = projects.iter().find(|p| same_dir(&p.dir, &repo.source));
                add(Place {
                    id: place_id("worktree", &set.name, &repo.name),
                    kind: PlaceKind::Worktree,
                    name: name_of(&set.name, &repo.name, repos.len() > 1),
                    project: owner.map_or(&run.project, |p| &p.project).clone(),
                    dir: dir.clone(),
                    // Never the repository above: that one is not a place of the task.
                    is_git: dir.join(".git").exists(),
                });
            }
        }
    }
    places
}

fn name_of(name: &str, repo: &str, several: bool) -> String {
    if several {
        format!("{name} / {repo}")
    } else {
        name.to_owned()
    }
}

/// The top of the repository `dir` is in, without running git; `dir` itself outside of one.
fn top_of(dir: &Path) -> (PathBuf, bool) {
    match dir.ancestors().find(|d| d.join(".git").exists()) {
        Some(top) => (top.to_path_buf(), true),
        None => (dir.to_path_buf(), false),
    }
}

/// FNV-1a: the same in every version of the app, unlike the hashers of the standard library.
fn place_id(kind: &str, owner: &str, repo: &str) -> String {
    let hash = format!("{kind}\0{owner}\0{repo}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

/// A path without the `\\?\` form that lifts the length limit of Windows.
fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.to_owned(),
        },
        None => text,
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let key = |path: &Path| {
        let text = plain(path);
        if cfg!(windows) {
            let text = text.replace('/', "\\").to_lowercase();
            text.trim_end_matches('\\').to_owned()
        } else {
            text.trim_end_matches('/').to_owned()
        }
    };
    key(a) == key(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::ReleaseRepo;
    use crate::workspace::WorkspaceMode;
    use honeypot_store::TaskLayout;
    use std::fs;

    fn repo(project: &str, name: &str, dir: &Path) -> ProjectRepo {
        ProjectRepo {
            project: project.into(),
            project_name: project.to_uppercase(),
            repo: name.to_owned(),
            dir: dir.to_path_buf(),
        }
    }

    #[test]
    fn projects_then_worktrees_each_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (api, web) = (tmp.path().join("api"), tmp.path().join("web"));
        fs::create_dir_all(api.join(".git")).unwrap();
        fs::create_dir_all(api.join("sub")).unwrap();
        fs::create_dir_all(&web).unwrap();
        let folder = TaskLayout::at(tmp.path().join("task"));
        let run = "run-1".into();
        let own = folder.worktree(&TaskLayout::run_worktree_name(&run));
        fs::create_dir_all(own.join("api")).unwrap();
        fs::create_dir_all(own.join("web")).unwrap();
        fs::create_dir_all(folder.worktree("ui").join("web")).unwrap();
        fs::create_dir_all(folder.worktree("ui").join("stranger")).unwrap();

        let projects = [
            repo("shop", "api", &api),
            repo("shop", "gone", &tmp.path().join("gone")),
            repo("site", "web", &web),
            // The same repository, from a folder in it.
            repo("tools", "api", &api.join("sub")),
        ];
        let source = |name: &str, dir: &Path| ReleaseRepo {
            name: name.into(),
            source: dir.to_path_buf(),
        };
        let runs = [TaskRun {
            project: "shop".into(),
            target: ReleaseTarget {
                execution: run.clone(),
                folder: folder.clone(),
                mode: WorkspaceMode::Worktree,
                worktrees: vec!["ui".into(), "removed".into()],
                repos: vec![source("api", &api), source("web", &web)],
            },
        }];
        let places = places_of(&projects, &runs);
        let own_name = TaskLayout::run_worktree_name(&run);
        let seen: Vec<(String, &str, bool)> = places
            .iter()
            .map(|p| (p.name.clone(), p.project.as_str(), p.is_git))
            .collect();
        assert_eq!(
            seen,
            [
                ("SHOP / api".to_owned(), "shop", true),
                ("SITE".to_owned(), "site", false),
                (format!("{own_name} / api"), "shop", false),
                (format!("{own_name} / web"), "site", false),
                ("ui".to_owned(), "site", false),
            ]
        );
        assert!(places[0].holds(&api.join("sub")));
        assert!(!places[1].holds(&api));
        let mut ids: Vec<&str> = places.iter().map(|p| p.id.as_str()).collect();
        assert!(ids.iter().all(|id| id.len() == 16));
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), places.len());
        assert_eq!(places_of(&projects, &runs), places, "stable");
    }

    #[test]
    fn long_paths_are_shown_as_people_write_them() {
        assert_eq!(plain(Path::new(r"\\?\C:\data\x")), r"C:\data\x");
        assert_eq!(plain(Path::new(r"\\?\UNC\srv\x")), r"\\srv\x");
        #[cfg(windows)]
        assert!(same_dir(
            Path::new(r"\\?\C:\Data\x"),
            Path::new("c:/data/X/")
        ));
    }
}
