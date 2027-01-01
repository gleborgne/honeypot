//! The branches of a task: where the work of each one is (not committed, here, on the server, in
//! `main`) and what the human may do next.

use honeypot_client::{PlaceCommit, PlaceFileChange, PlaceGit, PlaceKind, TaskPlace};
use honeypot_i18n::{tr, trf, trn};

use crate::delivery::{self, Way};

/// What moves the work one place further.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Commit,
    Push,
    Merge,
    /// Another way out than the merge: in no pile, offered beside them.
    PullRequest,
}

/// Work that waits at one point of its way, with the step that moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pile {
    pub step: Step,
    pub count: u32,
    /// The step may run now.
    pub ready: bool,
}

/// One place, with its work.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch<'a> {
    pub place: &'a TaskPlace,
    pub git: &'a PlaceGit,
    pub title: String,
    /// Said under the title.
    pub subtitle: String,
    /// The branch the work goes to: nothing to merge, a push gives the work to the team.
    pub on_main: bool,
    /// Files not committed.
    pub files: u32,
    /// Commits only on this computer.
    pub here: u32,
    /// Commits on the server that `main` does not have.
    pub server: u32,
    /// In the order of the work; the first one is the button to notice.
    pub steps: Vec<Step>,
}

/// The branches of one project.
#[derive(Debug, Clone, PartialEq)]
pub struct Repo<'a> {
    pub name: String,
    pub open: Vec<Branch<'a>>,
    /// Nothing left to do: `main` has everything.
    pub merged: Vec<&'a TaskPlace>,
    /// The folder of the project, on `main`, with nothing that waits.
    pub clean: Vec<Branch<'a>>,
}

/// A closed section says this; `alert`: something waits and no agent is on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitNote {
    pub text: String,
    pub alert: bool,
}

/// The name of the branch the work goes to.
pub fn main_name(git: &PlaceGit) -> &str {
    git.main.as_deref().unwrap_or("main")
}

/// `None`: a folder without git, or one with nothing to say.
fn branch(place: &TaskPlace) -> Option<Branch<'_>> {
    let git = place.git.as_ref()?;
    let on_main = git.main.is_none() || git.branch == git.main;
    let files = git.files.len() as u32;
    // Once `main` has the commits, sending them is the business of `main`.
    let here = if on_main {
        git.unpushed
    } else {
        git.unpushed.min(git.to_merge)
    };
    let server = if on_main {
        0
    } else {
        git.to_merge.saturating_sub(here)
    };
    let mut steps = Vec::new();
    // Detached: a commit would belong to no branch.
    if git.branch.is_some() && git.error.is_none() {
        if files > 0 && !conflicted(git) {
            steps.push(Step::Commit);
        }
        if here > 0 && git.has_remote {
            steps.push(Step::Push);
        }
        let sent = here == 0 || !git.has_remote;
        if !on_main && files == 0 && sent && git.to_merge > 0 {
            steps.push(Step::Merge);
        }
    }
    let name = git.branch.clone();
    let name = name.unwrap_or_else(|| tr("ui.thread.git.detached"));
    let (title, subtitle) = match place.kind {
        PlaceKind::Project => (name, tr("ui.thread.git.project_folder")),
        PlaceKind::Worktree => (place.name.clone(), name),
    };
    Some(Branch {
        place,
        git,
        title,
        subtitle,
        on_main,
        files,
        here,
        server,
        steps,
    })
}

fn conflicted(git: &PlaceGit) -> bool {
    git.files
        .iter()
        .any(|file| file.change == PlaceFileChange::Conflicted)
}

impl Branch<'_> {
    fn is_settled(&self) -> bool {
        self.files + self.here + self.server == 0 && self.git.error.is_none()
    }

    /// A merge in progress left files with a conflict.
    pub fn conflicted_files(&self) -> Vec<String> {
        self.git
            .files
            .iter()
            .filter(|file| file.change == PlaceFileChange::Conflicted)
            .map(|file| file.path.clone())
            .collect()
    }

    /// Where the work waits, in the order of its way.
    pub fn piles(&self) -> Vec<Pile> {
        // Without a server, every commit waits for the merge.
        let (push, merge) = if self.on_main || self.git.has_remote {
            (self.here, self.server)
        } else {
            (0, self.here + self.server)
        };
        [
            (Step::Commit, self.files),
            (Step::Push, push),
            (Step::Merge, merge),
        ]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(step, count)| Pile {
            step,
            count,
            ready: self.steps.contains(&step),
        })
        .collect()
    }

    /// The commits that wait for this step, newest first. Git gives 50 of them at most.
    pub fn commits(&self, step: Step) -> Vec<&PlaceCommit> {
        let all = self.on_main || !self.git.has_remote;
        self.git
            .commits
            .iter()
            .filter(|commit| all || commit.pushed == (step == Step::Merge))
            .collect()
    }

    /// One line for a folded branch.
    pub fn summary(&self) -> String {
        if self.steps.first() == Some(&Step::Merge) {
            return tr("ui.thread.git.ready");
        }
        let parts = parts(0, self.files, self.here, 0);
        if parts.is_empty() {
            tr("ui.thread.git.empty")
        } else {
            parts
        }
    }

    /// Where its commits are, when none of them waits to be sent. `None`: the lists say it.
    pub fn server_words(&self) -> Option<String> {
        if self.git.branch.is_none() || self.git.error.is_some() {
            return None;
        }
        match (self.git.has_remote, self.here + self.server) {
            (false, _) => Some(tr("ui.thread.git.server.none")),
            // A branch just started has nothing to send.
            (true, 0) if !self.on_main => None,
            (true, _) if self.here == 0 => Some(tr("ui.thread.git.server.all_sent")),
            (true, _) => None,
        }
    }

    /// What a step asks before it runs: a question, and what will happen.
    pub fn question(&self, step: Step) -> (String, String) {
        let main = ("main", main_name(self.git).to_owned());
        match step {
            Step::Commit => (
                trn("ui.thread.git.commit.title", self.files),
                tr("ui.thread.git.commit.why"),
            ),
            Step::Push => {
                let why = if self.on_main {
                    "ui.thread.git.push.why_main"
                } else {
                    "ui.thread.git.push.why"
                };
                let mut why = trf(why, std::slice::from_ref(&main));
                if self.files > 0 {
                    why.push(' ');
                    why.push_str(&trn("ui.thread.git.push.files_stay", self.files));
                }
                (trn("ui.thread.git.push.title", self.here), why)
            }
            Step::PullRequest => {
                let asked = delivery::line_of(self.place, self.git).question(Way::PullRequest);
                (asked.title, asked.why)
            }
            Step::Merge => (
                trf("ui.thread.git.merge.title", std::slice::from_ref(&main)),
                trf(
                    "ui.thread.git.merge.why",
                    &[("n", self.git.to_merge.to_string()), main],
                ),
            ),
        }
    }

    /// The button that does it.
    pub fn step_label(&self, step: Step) -> String {
        match step {
            Step::Commit => trn("ui.thread.git.commit.go", self.files),
            Step::Push => trn("ui.thread.git.push.go", self.here),
            Step::PullRequest => delivery::line_of(self.place, self.git).label(Way::PullRequest),
            Step::Merge => trf(
                "ui.thread.git.merge.go",
                &[("main", main_name(self.git).to_owned())],
            ),
        }
    }
}

/// The first branch with commits the server does not have, and that can be sent now.
pub fn to_push<'a>(repos: &[Repo<'a>]) -> Option<Branch<'a>> {
    let open = repos.iter().flat_map(|repo| &repo.open);
    let mut ready = open.filter(|branch| branch.steps.contains(&Step::Push));
    ready.next().cloned()
}

/// The branches by project, in the order of the places.
pub fn repos(places: &[TaskPlace]) -> Vec<Repo<'_>> {
    let mut repos: Vec<(String, Repo)> = Vec::new();
    for place in places {
        let Some(branch) = branch(place) else {
            continue;
        };
        let key = place
            .project
            .as_ref()
            .map_or_else(|| place.name.clone(), ToString::to_string);
        let at = repos
            .iter()
            .position(|(k, _)| *k == key)
            .unwrap_or_else(|| {
                let repo = Repo {
                    name: repo_name(places, place, &key),
                    open: Vec::new(),
                    merged: Vec::new(),
                    clean: Vec::new(),
                };
                repos.push((key, repo));
                repos.len() - 1
            });
        let repo = &mut repos[at].1;
        // A branch an agent works on has nothing in it yet, but it is not done.
        if !branch.is_settled() || (!branch.on_main && !branch.git.agents.is_empty()) {
            repo.open.push(branch);
        } else if !branch.on_main {
            repo.merged.push(place);
        } else {
            repo.clean.push(branch);
        }
    }
    repos.into_iter().map(|(_, repo)| repo).collect()
}

/// The name of the project: the one of its folder, unless it has several.
fn repo_name(places: &[TaskPlace], place: &TaskPlace, key: &str) -> String {
    let mut folders = places
        .iter()
        .filter(|p| p.kind == PlaceKind::Project && p.project == place.project);
    match (folders.next(), folders.next()) {
        (Some(folder), None) => folder.name.clone(),
        _ => key.to_owned(),
    }
}

fn parts(conflicts: usize, files: u32, here: u32, ready: usize) -> String {
    let parts: Vec<String> = [
        (conflicts, "ui.thread.git.note.conflicts"),
        (files as usize, "ui.thread.git.note.files"),
        (here as usize, "ui.thread.git.note.commits"),
        (ready, "ui.thread.git.note.ready"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, key)| trn(key, count))
    .collect();
    parts.join(", ")
}

/// "5 files not committed, 3 commits not sent"; `None`: the task has no branch. `conflicts`:
/// merges that git refused.
pub fn note(places: &[TaskPlace], conflicts: usize) -> Option<GitNote> {
    let mut repos = repos(places);
    // A folder that is clean is no news.
    repos.retain(|repo| !repo.open.is_empty() || !repo.merged.is_empty());
    if repos.is_empty() {
        return None;
    }
    let open: Vec<&Branch> = repos.iter().flat_map(|repo| &repo.open).collect();
    let files: u32 = open.iter().map(|b| b.files).sum();
    let here: u32 = open.iter().map(|b| b.here).sum();
    let ready = open
        .iter()
        .filter(|b| b.steps.first() == Some(&Step::Merge))
        .count()
        .saturating_sub(conflicts);
    let parts = parts(conflicts, files, here, ready);
    let text = if !parts.is_empty() {
        parts
    } else if open.is_empty() {
        tr("ui.thread.git.note.all_merged")
    } else {
        tr("ui.thread.git.note.all_sent")
    };
    let waits = |b: &&Branch| !b.steps.is_empty() && b.git.agents.is_empty();
    Some(GitNote {
        text,
        alert: conflicts > 0 || open.iter().any(waits),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::ChangedFile;
    use honeypot_core::AgentRef;

    fn place(id: &str, branch: &str, change: impl FnOnce(&mut PlaceGit)) -> TaskPlace {
        let mut git = PlaceGit {
            branch: Some(branch.into()),
            main: Some("main".into()),
            has_remote: true,
            ..PlaceGit::default()
        };
        change(&mut git);
        TaskPlace {
            id: id.into(),
            kind: if branch == "main" {
                PlaceKind::Project
            } else {
                PlaceKind::Worktree
            },
            name: id.into(),
            project: Some("demo".into()),
            path: "C:/p".into(),
            git: Some(git),
        }
    }

    fn file(path: &str, change: PlaceFileChange) -> ChangedFile {
        ChangedFile {
            path: path.into(),
            change,
            added: 1,
            removed: 0,
        }
    }

    fn steps(place: &TaskPlace) -> Vec<Step> {
        branch(place).unwrap().steps
    }

    #[test]
    fn each_step_comes_when_the_one_before_is_done() {
        let work = place("lot", "lot", |git| {
            git.files = vec![file("a.rs", PlaceFileChange::Added)];
            (git.unpushed, git.to_merge) = (1, 3);
        });
        assert_eq!(steps(&work), [Step::Commit, Step::Push]);
        let card = branch(&work).unwrap();
        assert_eq!((card.files, card.here, card.server), (1, 1, 2));
        let sent = place("lot", "lot", |git| (git.pushed, git.to_merge) = (2, 2));
        assert_eq!(steps(&sent), [Step::Merge]);
        let alone = place("lot", "lot", |git| {
            (git.unpushed, git.to_merge, git.has_remote) = (2, 2, false);
        });
        assert_eq!(steps(&alone), [Step::Merge], "no server: merge at once");
    }

    #[test]
    fn the_work_waits_in_piles_with_its_commits() {
        let commit = |id: &str, pushed| PlaceCommit {
            id: id.into(),
            short: id.into(),
            title: id.into(),
            author: String::new(),
            at: Default::default(),
            pushed,
        };
        let piles = |place: &TaskPlace| -> Vec<(Step, u32, bool)> {
            let piles = branch(place).unwrap().piles();
            piles.iter().map(|p| (p.step, p.count, p.ready)).collect()
        };
        let work = |has_remote| {
            place("lot", "lot", |git| {
                git.files = vec![file("a.rs", PlaceFileChange::Added)];
                git.commits = vec![commit("new", false), commit("old", has_remote)];
                (git.unpushed, git.to_merge) = (if has_remote { 1 } else { 2 }, 2);
                git.has_remote = has_remote;
            })
        };
        let sent = work(true);
        assert_eq!(
            piles(&sent),
            [
                (Step::Commit, 1, true),
                (Step::Push, 1, true),
                (Step::Merge, 1, false)
            ]
        );
        let ids = |place: &TaskPlace, step| -> Vec<String> {
            let branch = branch(place).unwrap();
            branch.commits(step).iter().map(|c| c.id.clone()).collect()
        };
        assert_eq!(ids(&sent, Step::Push), ["new"]);
        assert_eq!(ids(&sent, Step::Merge), ["old"]);
        let alone = work(false);
        assert_eq!(
            piles(&alone),
            [(Step::Commit, 1, true), (Step::Merge, 2, false)]
        );
        assert_eq!(ids(&alone, Step::Merge), ["new", "old"]);
    }

    #[test]
    fn nothing_to_do_on_a_detached_or_broken_place_nor_a_merge_on_main() {
        let detached = place("lot", "lot", |git| {
            git.branch = None;
            (git.unpushed, git.to_merge) = (2, 2);
        });
        assert_eq!(steps(&detached), []);
        let broken = place("lot", "lot", |git| {
            git.error = Some("git: not found".into());
            git.to_merge = 1;
        });
        assert_eq!(steps(&broken), []);
        let main = place("demo", "main", |git| git.unpushed = 2);
        assert_eq!(steps(&main), [Step::Push]);
        let conflict = place("lot", "lot", |git| {
            git.files = vec![file("a.rs", PlaceFileChange::Conflicted)];
        });
        assert_eq!(steps(&conflict), []);
        assert_eq!(branch(&conflict).unwrap().conflicted_files(), ["a.rs"]);
    }

    #[test]
    fn branches_by_project_the_merged_ones_apart() {
        let places = [
            place("Demo", "main", |_| {}),
            // Merged here, `main` not sent yet: its commits are the business of `main`.
            place("lot-1", "lot-1", |git| git.unpushed = 2),
            place("lot-2", "lot-2", |git| (git.pushed, git.to_merge) = (1, 1)),
            // Just started.
            place("lot-3", "lot-3", |git| {
                git.agents = vec![AgentRef {
                    execution: "e1".into(),
                    agent: "dev".into(),
                }];
            }),
        ];
        let repos = repos(&places);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].name, "Demo");
        let open: Vec<_> = repos[0].open.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(open, ["lot-2", "lot-3"]);
        assert_eq!(repos[0].merged[0].id, "lot-1");
    }

    #[test]
    fn a_branch_says_where_its_commits_are() {
        let words = |place: &TaskPlace| branch(place).unwrap().server_words();
        let sent = Some(tr("ui.thread.git.server.all_sent"));
        let main = place("Demo", "main", |_| {});
        assert_eq!(words(&main), sent);
        let lot = place("lot", "lot", |git| (git.pushed, git.to_merge) = (1, 1));
        assert_eq!(words(&lot), sent);
        assert_eq!(words(&place("lot", "lot", |_| {})), None, "just started");
        let waits = place("Demo", "main", |git| git.unpushed = 2);
        assert_eq!(words(&waits), None, "the list says it");
        let alone = place("Demo", "main", |git| git.has_remote = false);
        assert_eq!(words(&alone), Some(tr("ui.thread.git.server.none")));

        let places = [main, waits];
        let repos = repos(&places);
        assert_eq!(repos[0].clean.len(), 1);
        assert_eq!(to_push(&repos).unwrap().here, 2);
        assert_eq!(note(&places[..1], 0), None, "a clean folder is no news");
    }

    #[test]
    fn the_note_calls_when_no_agent_is_on_it() {
        assert_eq!(note(&[], 0), None);
        let busy = place("lot", "lot", |git| {
            git.files = vec![file("a.rs", PlaceFileChange::Added)];
            git.agents = vec![AgentRef {
                execution: "e1".into(),
                agent: "dev".into(),
            }];
        });
        assert!(!note(std::slice::from_ref(&busy), 0).unwrap().alert);
        assert!(note(&[busy], 1).unwrap().alert);
        let ready = place("lot", "lot", |git| (git.pushed, git.to_merge) = (1, 1));
        assert!(note(&[ready], 0).unwrap().alert);
        let merged = place("lot", "lot", |_| {});
        assert!(!note(&[merged], 0).unwrap().alert);
    }
}
